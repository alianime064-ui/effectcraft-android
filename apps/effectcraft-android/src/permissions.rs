//! Runtime media-read permissions on Android (API 26–35+) via JNI.
//!
//! Files inside EffectCraft's own app directories (`projects/`, `renders/`, `fonts/`) never need
//! runtime permissions. When the user browses shared device folders (`DCIM/Camera`, `Movies`,
//! `Download`, `Pictures`, `Music`) from the in-app file picker, Android requires runtime media
//! permission (`READ_MEDIA_VIDEO` / `READ_MEDIA_IMAGES` / `READ_MEDIA_AUDIO` on Android 13+, or
//! `READ_EXTERNAL_STORAGE` on Android 8–12).

use std::mem::ManuallyDrop;

use android_activity::AndroidApp;
use jni::objects::{JObject, JValue};

const REQUEST_CODE_MEDIA: i32 = 1001;

fn required_permissions(sdk_version: i32) -> &'static [&'static str] {
    if sdk_version >= 33 {
        &[
            "android.permission.READ_MEDIA_VIDEO",
            "android.permission.READ_MEDIA_IMAGES",
            "android.permission.READ_MEDIA_AUDIO",
        ]
    } else {
        &["android.permission.READ_EXTERNAL_STORAGE"]
    }
}

fn with_activity<T>(
    app: &AndroidApp,
    f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T, String> {
    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return Err("Android Activity JNI pointers unavailable".into());
    }
    let vm = unsafe { jni::JavaVM::from_raw(vm_ptr) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let activity = ManuallyDrop::new(unsafe { JObject::from_raw(act_ptr) });
    let out = env.with_local_frame(16, |env| f(env, &activity));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    out.map_err(|e| e.to_string())
}

/// Whether shared-storage media permissions have already been granted by the user.
pub fn has_media_access(app: &AndroidApp) -> bool {
    let perms = required_permissions(AndroidApp::sdk_version());
    with_activity(app, |env, activity| {
        for perm in perms {
            let jperm = env.new_string(perm)?;
            let status = env
                .call_method(activity, "checkSelfPermission", "(Ljava/lang/String;)I", &[JValue::Object(jperm.as_ref())])?
                .i()?;
            if status != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    })
    .unwrap_or(false)
}

/// Trigger Android's native runtime permission prompt for photos, videos, and audio.
pub fn request_media_access(app: &AndroidApp) -> Result<(), String> {
    let perms = required_permissions(AndroidApp::sdk_version());
    with_activity(app, |env, activity| {
        let string_cls = env.find_class("java/lang/String")?;
        let len = i32::try_from(perms.len()).unwrap_or(0);
        let array = env.new_object_array(len, string_cls, JObject::null())?;
        for (idx, perm) in perms.iter().enumerate() {
            let jperm = env.new_string(perm)?;
            let i = i32::try_from(idx).unwrap_or(0);
            env.set_object_array_element(&array, i, jperm)?;
        }
        env.call_method(
            activity,
            "requestPermissions",
            "([Ljava/lang/String;I)V",
            &[JValue::Object(array.as_ref()), JValue::Int(REQUEST_CODE_MEDIA)],
        )?;
        Ok(())
    })
}
