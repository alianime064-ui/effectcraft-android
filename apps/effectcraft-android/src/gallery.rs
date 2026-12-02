//! Automatic Android `MediaStore` Gallery publishing for finished Render Queue exports.
//!
//! By default EffectCraft writes exports inside its private app directory so encoding works at full
//! filesystem speed without storage-permission prompts. Wrapping [`effectcraft_host::FileExporter`]
//! in [`AndroidExporter`] forwards each completed single-file export (`.mp4`, `.mov`, `.webm`,
//! `.gif`, `.png`, `.jpg`, `.webp`, `.wav`, …) to a background worker that streams a copy into
//! Android's `MediaStore` (`Movies/EffectCraft`, `Pictures/EffectCraft`, or `Music/EffectCraft`).
//! Rendered videos appear immediately in the phone's Gallery and other apps without manual copying.

use std::io::Read;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use android_activity::AndroidApp;
use effectcraft_engine::project::render_queue::{OutputFormat, RenderSettings};
use effectcraft_engine::{ExportJob, ExportResult, Exporter};
use effectcraft_host::FileExporter;
use jni::objects::{JObject, JValue};

#[derive(Clone, Copy)]
struct MediaTarget {
    collection_class: &'static str,
    relative_dir: &'static str,
    mime: &'static str,
}

fn classify_path(path: &Path) -> Option<MediaTarget> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Video$Media",
            relative_dir: "Movies/EffectCraft",
            mime: "video/mp4",
        }),
        "mov" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Video$Media",
            relative_dir: "Movies/EffectCraft",
            mime: "video/quicktime",
        }),
        "webm" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Video$Media",
            relative_dir: "Movies/EffectCraft",
            mime: "video/webm",
        }),
        "mkv" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Video$Media",
            relative_dir: "Movies/EffectCraft",
            mime: "video/x-matroska",
        }),
        "gif" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Images$Media",
            relative_dir: "Pictures/EffectCraft",
            mime: "image/gif",
        }),
        "png" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Images$Media",
            relative_dir: "Pictures/EffectCraft",
            mime: "image/png",
        }),
        "jpg" | "jpeg" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Images$Media",
            relative_dir: "Pictures/EffectCraft",
            mime: "image/jpeg",
        }),
        "webp" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Images$Media",
            relative_dir: "Pictures/EffectCraft",
            mime: "image/webp",
        }),
        "wav" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Audio$Media",
            relative_dir: "Music/EffectCraft",
            mime: "audio/wav",
        }),
        "mp3" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Audio$Media",
            relative_dir: "Music/EffectCraft",
            mime: "audio/mpeg",
        }),
        "flac" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Audio$Media",
            relative_dir: "Music/EffectCraft",
            mime: "audio/flac",
        }),
        "m4a" | "aac" => Some(MediaTarget {
            collection_class: "android/provider/MediaStore$Audio$Media",
            relative_dir: "Music/EffectCraft",
            mime: "audio/mp4",
        }),
        _ => None,
    }
}

/// Start the background `MediaStore` publisher thread. Returns `(path_sender, status_receiver)`.
pub fn start_worker(android_app: AndroidApp) -> (Sender<PathBuf>, Receiver<String>) {
    let (path_tx, path_rx) = channel::<PathBuf>();
    let (status_tx, status_rx) = channel::<String>();
    let _ = std::thread::Builder::new().name("ec-mediastore".into()).spawn(move || {
        while let Ok(path) = path_rx.recv() {
            if !path.is_file() {
                continue;
            }
            match publish_to_mediastore(&android_app, &path) {
                Ok(Some(dest)) => {
                    log::info!("published export to Android MediaStore: {dest}");
                    let _ = status_tx.send(format!("Saved copy to Gallery ({dest})"));
                }
                Ok(None) => {}
                Err(e) => {
                    log::warn!("MediaStore export skipped for {}: {e}", path.display());
                }
            }
        }
    });
    (path_tx, status_rx)
}

/// Publish a single media file into Android's `MediaStore`, returning its Gallery relative path.
pub fn publish_to_mediastore(app: &AndroidApp, path: &Path) -> Result<Option<String>, String> {
    let Some(target) = classify_path(path) else {
        return Ok(None);
    };
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()).filter(|s| !s.is_empty()) else {
        return Err("missing output filename".into());
    };
    let mut source = std::fs::File::open(path).map_err(|e| e.to_string())?;

    let vm_ptr = app.vm_as_ptr().cast::<jni::sys::JavaVM>();
    let act_ptr = app.activity_as_ptr().cast::<jni::sys::_jobject>();
    if vm_ptr.is_null() || act_ptr.is_null() {
        return Err("Android Activity JNI pointers unavailable".into());
    }
    let sdk = AndroidApp::sdk_version();
    let vm = unsafe { jni::JavaVM::from_raw(vm_ptr) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let activity = ManuallyDrop::new(unsafe { JObject::from_raw(act_ptr) });

    let res = env.with_local_frame(32, |env| -> jni::errors::Result<String> {
        let resolver = env.call_method(&*activity, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?.l()?;
        let media_cls = env.find_class(target.collection_class)?;
        let collection_uri = env.get_static_field(media_cls, "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")?.l()?;

        let values = env.new_object("android/content/ContentValues", "()V", &[])?;
        let k_name = env.new_string("_display_name")?;
        let v_name = env.new_string(file_name)?;
        env.call_method(
            &values,
            "put",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(k_name.as_ref()), JValue::Object(v_name.as_ref())],
        )?;

        let k_mime = env.new_string("mime_type")?;
        let v_mime = env.new_string(target.mime)?;
        env.call_method(
            &values,
            "put",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(k_mime.as_ref()), JValue::Object(v_mime.as_ref())],
        )?;

        if sdk >= 29 {
            let k_rel = env.new_string("relative_path")?;
            let v_rel = env.new_string(target.relative_dir)?;
            env.call_method(
                &values,
                "put",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(k_rel.as_ref()), JValue::Object(v_rel.as_ref())],
            )?;
            let k_pending = env.new_string("is_pending")?;
            let one = env.new_object("java/lang/Integer", "(I)V", &[JValue::Int(1)])?;
            env.call_method(
                &values,
                "put",
                "(Ljava/lang/String;Ljava/lang/Integer;)V",
                &[JValue::Object(k_pending.as_ref()), JValue::Object(&one)],
            )?;
        }

        let item_uri = env
            .call_method(
                &resolver,
                "insert",
                "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
                &[JValue::Object(&collection_uri), JValue::Object(&values)],
            )?
            .l()?;
        if item_uri.is_null() {
            return Err(jni::errors::Error::NullPtr("MediaStore.insert returned null URI"));
        }

        let out_stream = env
            .call_method(
                &resolver,
                "openOutputStream",
                "(Landroid/net/Uri;)Ljava/io/OutputStream;",
                &[JValue::Object(&item_uri)],
            )?
            .l()?;
        if out_stream.is_null() {
            return Err(jni::errors::Error::NullPtr("ContentResolver.openOutputStream returned null"));
        }

        let chunk_len: usize = 64 * 1024;
        let jbuf = env.new_byte_array(64 * 1024)?;
        let mut rbuf = vec![0u8; chunk_len];
        let mut ibuf = vec![0i8; chunk_len];

        loop {
            let n = match source.read(&mut rbuf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            for (dst, &src) in ibuf.iter_mut().zip(rbuf.iter()).take(n) {
                *dst = src as i8;
            }
            if let Some(slice) = ibuf.get(..n) {
                env.set_byte_array_region(&jbuf, 0, slice)?;
                let len_i32 = i32::try_from(n).unwrap_or(0);
                env.call_method(
                    &out_stream,
                    "write",
                    "([BII)V",
                    &[JValue::Object(jbuf.as_ref()), JValue::Int(0), JValue::Int(len_i32)],
                )?;
            }
        }

        let _ = env.call_method(&out_stream, "flush", "()V", &[]);
        let _ = env.call_method(&out_stream, "close", "()V", &[]);

        if sdk >= 29 {
            let done_values = env.new_object("android/content/ContentValues", "()V", &[])?;
            let k_pending = env.new_string("is_pending")?;
            let zero = env.new_object("java/lang/Integer", "(I)V", &[JValue::Int(0)])?;
            env.call_method(
                &done_values,
                "put",
                "(Ljava/lang/String;Ljava/lang/Integer;)V",
                &[JValue::Object(k_pending.as_ref()), JValue::Object(&zero)],
            )?;
            let null_str = JObject::null();
            let null_arr = JObject::null();
            let _ = env.call_method(
                &resolver,
                "update",
                "(Landroid/net/Uri;Landroid/content/ContentValues;Ljava/lang/String;[Ljava/lang/String;)I",
                &[
                    JValue::Object(&item_uri),
                    JValue::Object(&done_values),
                    JValue::Object(&null_str),
                    JValue::Object(&null_arr),
                ],
            )?;
        }

        Ok(format!("{}/{file_name}", target.relative_dir))
    });

    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    res.map(Some).map_err(|e| e.to_string())
}

/// [`Exporter`] wrapper that publishes finished single-file exports to Android's `MediaStore`.
pub struct AndroidExporter {
    inner: FileExporter,
    gallery_tx: Sender<PathBuf>,
}

impl AndroidExporter {
    pub fn new(gallery_tx: Sender<PathBuf>) -> Self {
        Self { inner: FileExporter::default(), gallery_tx }
    }
}

impl Exporter for AndroidExporter {
    fn formats(&self) -> Vec<OutputFormat> {
        self.inner.formats()
    }

    fn supports_skip_existing(&self, settings: &RenderSettings) -> bool {
        self.inner.supports_skip_existing(settings)
    }

    fn export(&self, job: &ExportJob, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<ExportResult, String> {
        let result = self.inner.export(job, progress)?;
        // Image sequences write many numbered frames to a folder; publish standalone files only.
        if result.frames <= 1 || !result.path.contains('#') {
            let p = PathBuf::from(&result.path);
            if p.is_file() {
                let _ = self.gallery_tx.send(p);
            }
        }
        Ok(result)
    }

    fn export_async<'a>(
        &'a self,
        job: &'a ExportJob<'a>,
        progress: &'a mut dyn FnMut(u64, u64) -> bool,
    ) -> effectcraft_engine::render_queue::LocalFuture<'a, Result<ExportResult, String>> {
        let tx = self.gallery_tx.clone();
        Box::pin(async move {
            let result = self.inner.export_async(job, progress).await?;
            let p = PathBuf::from(&result.path);
            if p.is_file() {
                let _ = tx.send(p);
            }
            Ok(result)
        })
    }
}
