//! Config backup in Android's shared storage.
//!
//! `Android/data/<pkg>` is deleted on uninstall, so the file backup beside the
//! config cannot survive one. `Download/` can — but MediaStore is not a route to
//! it: uninstalling NULLs the row's `owner_package_name`, and MediaStore only
//! shows an app its own rows, so the reinstalled app cannot read (or even see)
//! the copy it wrote before. `MANAGE_EXTERNAL_STORAGE` lifts that, and with it
//! the file is an ordinary path, so the I/O here is plain `std::fs` — JNI is only
//! needed to find the directory and to ask for the grant.
//!
//! Everything is best effort: a failed backup must never fail the save that
//! triggered it, and a failed restore must fall through to defaults.

use std::path::PathBuf;

use jni::objects::{JObject, JString, JValue};
use jni::refs::Reference as _;
use jni::sys::jobject;
use jni::{Env, jni_sig, jni_str};

/// The name the file gets in `Download/`.
const NAME: &str = "torrentx-config.json";
/// `Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION`.
const ACTION_ALL_FILES: &str = "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION";

/// Run `f` with a JNI env and the activity as the Android `Context`.
///
/// jni 0.22 only hands out an `Env` inside a closure, so the context object is
/// built there too — `JObject::from_raw` needs the env it belongs to.
fn with_env<T>(f: impl FnOnce(&mut Env, &JObject) -> Option<T>) -> Option<T> {
    let (vm_ptr, ctx_ptr) = crate::android_vm_and_activity()?;
    let vm = unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) };
    vm.attach_current_thread(|env| -> Result<Option<T>, jni::errors::Error> {
        let ctx = unsafe { JObject::from_raw(env, ctx_ptr as jobject) };
        Ok(f(env, &ctx))
    })
    .ok()
    .flatten()
}

/// `Environment.isExternalStorageManager()` — true once the user grants
/// "All files access".
fn is_manager(env: &mut Env) -> bool {
    env.find_class(jni_str!("android/os/Environment"))
        .and_then(|c| {
            env.call_static_method(
                c,
                jni_str!("isExternalStorageManager"),
                jni_sig!("()Z"),
                &[],
            )
        })
        .and_then(|v| v.z())
        .unwrap_or(false)
}

/// `/storage/emulated/0/Download`, via `Environment.getExternalStoragePublicDirectory`.
fn downloads_dir(env: &mut Env) -> Option<PathBuf> {
    let class = env.find_class(jni_str!("android/os/Environment")).ok()?;
    let kind = env.new_string("Download").ok()?;
    let file = env
        .call_static_method(
            class,
            jni_str!("getExternalStoragePublicDirectory"),
            jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
            &[JValue::Object(&kind)],
        )
        .ok()?
        .l()
        .ok()?;
    let path = env
        .call_method(
            &file,
            jni_str!("getAbsolutePath"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    let path = unsafe { JString::from_raw(env, path.into_raw()) };
    let s = env.get_string(&path).ok()?.to_str().into_owned();
    Some(PathBuf::from(s))
}

/// The backup path, or `None` while the grant is missing.
fn path() -> Option<PathBuf> {
    with_env(|env, _| {
        if !is_manager(env) {
            return None;
        }
        downloads_dir(env)
    })
    .map(|d| d.join(NAME))
}

/// True once the user has granted "All files access".
pub(crate) fn is_granted() -> bool {
    with_env(|env, _| Some(is_manager(env))).unwrap_or(false)
}

/// `is_granted` costs a JNI round-trip and the Settings row asks every frame.
/// ponytail: 1 s cache — a grant made in Settings shows up within a second.
pub(crate) fn is_granted_cached() -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static AT: AtomicU64 = AtomicU64::new(u64::MAX);
    static VAL: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if AT.load(Ordering::Relaxed) == now {
        return VAL.load(Ordering::Relaxed) == 1;
    }
    let v = is_granted();
    VAL.store(v as u64, Ordering::Relaxed);
    AT.store(now, Ordering::Relaxed);
    v
}

/// Write `bytes` to `Download/torrentx-config.json`.
pub(crate) fn save(bytes: &str) -> Option<()> {
    std::fs::write(path()?, bytes).ok()
}

/// Read the backup back, or `None` when there is none (or no grant).
pub(crate) fn load() -> Option<String> {
    std::fs::read_to_string(path()?).ok()
}

/// Send the user to the "All files access" toggle for this app. Fire and forget:
/// the grant is picked up by the next launch, which is when a restore matters.
pub(crate) fn request_permission() {
    let _ = with_env(|env, ctx| {
        let action = env.new_string(ACTION_ALL_FILES).ok()?;
        let intent = env
            .new_object(
                jni_str!("android/content/Intent"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&action)],
            )
            .ok()?;
        let pkg = env
            .call_method(
                ctx,
                jni_str!("getPackageName"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .ok()?
            .l()
            .ok()?;
        let pkg = unsafe { JString::from_raw(env, pkg.into_raw()) };
        let pkg = env.get_string(&pkg).ok()?.to_str().into_owned();
        let uri_str = env.new_string(format!("package:{pkg}")).ok()?;
        let uri_class = env.find_class(jni_str!("android/net/Uri")).ok()?;
        let uri = env
            .call_static_method(
                uri_class,
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(&uri_str)],
            )
            .ok()?
            .l()
            .ok()?;
        env.call_method(
            &intent,
            jni_str!("setData"),
            jni_sig!("(Landroid/net/Uri;)Landroid/content/Intent;"),
            &[JValue::Object(&uri)],
        )
        .ok()?;
        env.call_method(
            ctx,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )
        .ok()?;
        Some(())
    });
}
