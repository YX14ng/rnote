//! Entry points of the handwriting search: the fragments the recognizer still has to read,
//! storing what it read, and searching. The index is a file per notebook in the app's cache.

use std::path::Path;

use jni::EnvUnowned;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JObject, JString};
use jni::sys::jlong;

use super::common::{BridgeError, document_from_handle};
use crate::ink_index::fragments::InkStroke;
use crate::ink_index::store::{self, InkIndex};
use crate::rnote_document::{InkSearch, pending_json};

/// `static native long inkStrokes(long handle)`: the pen strokes of the document, taken out
/// on its thread for [`inkPendingOf`], which frees them. Only that call may use the result.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_yx14ng_rnote_viewer_NativeBridge_inkStrokes<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    handle: jlong,
) -> jlong {
    unowned_env
        .with_env(|_env| -> Result<jlong, BridgeError> {
            // SAFETY: `handle` comes from `NativeDocument`, which upholds the module invariants.
            let document = unsafe { document_from_handle(handle) }?;
            Ok(Box::into_raw(Box::new(document.ink_strokes())) as jlong)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native String inkPendingOf(long strokes, String indexPath, String language)`:
/// the fragments with no reading yet, as JSON (see `RnoteDocument::ink_pending_json`), from
/// strokes taken out with `inkStrokes`, on any thread; frees
/// `strokes`, which must not be used again.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_yx14ng_rnote_viewer_NativeBridge_inkPendingOf<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    strokes: jlong,
    index_path: JString<'caller>,
    language: JString<'caller>,
) -> JObject<'caller> {
    if strokes == 0 {
        return JObject::null();
    }
    // SAFETY: Non-zero handles come from `Box::into_raw` in `inkStrokes`, and `InkIndexer`
    // hands each one to this call exactly once.
    let strokes = unsafe { Box::from_raw(strokes as *mut Vec<InkStroke>) };
    unowned_env
        .with_env(|env| -> Result<JObject<'caller>, BridgeError> {
            let index_path = index_path.try_to_string(env)?;
            let language = language.try_to_string(env)?;
            let json = pending_json(&strokes, Path::new(&index_path), &language)?;
            Ok(env.new_string(json)?.into())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native void inkAddAll(String indexPath, String language, String readingsJson)`:
/// keeps what the recognizer read in several fragments, as JSON
/// `[{"hash": ..., "rect": [left, top, right, bottom], "candidates": [...]}]`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_yx14ng_rnote_viewer_NativeBridge_inkAddAll<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    index_path: JString<'caller>,
    language: JString<'caller>,
    readings_json: JString<'caller>,
) {
    unowned_env
        .with_env(|env| -> Result<(), BridgeError> {
            let index_path = index_path.try_to_string(env)?;
            let language = language.try_to_string(env)?;
            let readings: Vec<store::Reading> =
                serde_json::from_str(&readings_json.try_to_string(env)?)
                    .map_err(anyhow::Error::from)?;
            store::add_readings(Path::new(&index_path), &language, &readings)?;
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native long inkSearchBegin(long handle)`: the writing and the text boxes of the
/// document, taken out on its thread for [`inkSearchRun`], which frees them.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_yx14ng_rnote_viewer_NativeBridge_inkSearchBegin<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    handle: jlong,
) -> jlong {
    unowned_env
        .with_env(|_env| -> Result<jlong, BridgeError> {
            // SAFETY: `handle` comes from `NativeDocument`, which upholds the module invariants.
            let document = unsafe { document_from_handle(handle) }?;
            Ok(Box::into_raw(Box::new(document.begin_ink_search())) as jlong)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native String inkSearchRun(long search, String indexPath, String query)`: where
/// the query is in what `inkSearchBegin` took, as JSON `[{"rects": [[left, top, right,
/// bottom], ...]}]` in reading order, on any thread; frees `search`, which must not be used
/// again.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_yx14ng_rnote_viewer_NativeBridge_inkSearchRun<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    search: jlong,
    index_path: JString<'caller>,
    query: JString<'caller>,
) -> JObject<'caller> {
    if search == 0 {
        return JObject::null();
    }
    // SAFETY: Non-zero handles come from `Box::into_raw` in `inkSearchBegin`, and `InkSearch`
    // hands each one to this call exactly once.
    let search = unsafe { Box::from_raw(search as *mut InkSearch) };
    unowned_env
        .with_env(|env| -> Result<JObject<'caller>, BridgeError> {
            let index_path = index_path.try_to_string(env)?;
            let query = query.try_to_string(env)?;
            let json = search.run_json(Path::new(&index_path), &query)?;
            Ok(env.new_string(json)?.into())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `static native String inkLanguage(String indexPath, String fallback)`: the language the
/// index at `indexPath` was read in, or `fallback` without one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_yx14ng_rnote_viewer_NativeBridge_inkLanguage<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    index_path: JString<'caller>,
    fallback: JString<'caller>,
) -> JObject<'caller> {
    unowned_env
        .with_env(|env| -> Result<JObject<'caller>, BridgeError> {
            let index_path = index_path.try_to_string(env)?;
            let language = InkIndex::stored_language(Path::new(&index_path))
                .map_or_else(|| fallback.try_to_string(env), Ok)?;
            Ok(env.new_string(language)?.into())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}
