mod backup;
mod db;
mod export_epub;
mod export_pdf;
mod models;
mod publication;
mod richtext;
mod tts;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use db::{Database, db_path};
use models::{Book, BookWithPages, NewBookInput, Page, SavePageInput, UpdateBookInput};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tauri::{Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Default)]
struct DirtyFlag(Arc<AtomicBool>);

async fn run_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("Background task failed: {e}"))?
}

fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('-');
    if trimmed.is_empty() {
        "pagemaster-book".to_string()
    } else {
        trimmed.replace(' ', "-")
    }
}

#[tauri::command]
fn set_dirty_state(dirty: State<'_, DirtyFlag>, is_dirty: bool) {
    dirty.0.store(is_dirty, Ordering::SeqCst);
}

#[tauri::command]
fn confirm_close(window: tauri::Window, dirty: State<'_, DirtyFlag>) -> Result<(), String> {
    dirty.0.store(false, Ordering::SeqCst);
    window
        .destroy()
        .map_err(|e| format!("Could not close window: {e}"))
}

#[tauri::command]
async fn list_books(state: State<'_, Database>) -> Result<Vec<Book>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.list_books()).await
}

#[tauri::command]
async fn get_book(state: State<'_, Database>, id: String) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.get_book(&id)).await
}

#[tauri::command]
async fn create_book(
    state: State<'_, Database>,
    input: NewBookInput,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.create_book(&input)).await
}

#[tauri::command]
async fn delete_book(state: State<'_, Database>, id: String) -> Result<(), String> {
    let db = state.inner().clone();
    run_blocking(move || db.delete_book(&id)).await
}

#[tauri::command]
async fn update_book(state: State<'_, Database>, input: UpdateBookInput) -> Result<Book, String> {
    let db = state.inner().clone();
    run_blocking(move || db.update_book(&input)).await
}

#[tauri::command]
async fn pick_cover_image(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
) -> Result<Option<Book>, String> {
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choose Book Cover Image")
            .add_filter("Images (PNG, JPG, WebP)", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected image location: {e}"))?;
    let db = state.inner().clone();
    let updated = run_blocking(move || db.set_cover_image(&id, &path)).await?;
    Ok(Some(updated))
}

#[tauri::command]
async fn remove_cover_image(state: State<'_, Database>, id: String) -> Result<Book, String> {
    let db = state.inner().clone();
    run_blocking(move || db.remove_cover_image(&id)).await
}

#[tauri::command]
async fn read_cover_image(
    state: State<'_, Database>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.read_cover_image_data_uri(&id)).await
}

#[tauri::command]
async fn save_page(state: State<'_, Database>, input: SavePageInput) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || db.save_page(&input)).await
}

#[tauri::command]
async fn pick_page_image(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Option<Page>, String> {
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choose Page Illustration")
            .add_filter("Images (PNG, JPG, WebP)", &["png", "jpg", "jpeg", "webp"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected image location: {e}"))?;
    let db = state.inner().clone();
    let updated = run_blocking(move || db.set_page_image(&id, &page_id, &path)).await?;
    Ok(Some(updated))
}

#[tauri::command]
async fn remove_page_image(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || db.remove_page_image(&id, &page_id)).await
}

#[tauri::command]
async fn read_page_image(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.read_page_image_data_uri(&id, &page_id)).await
}

#[tauri::command]
async fn pick_page_audio(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Option<Page>, String> {
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choose Page Narration Audio")
            .add_filter(
                "Audio (WAV, MP3, OGG, M4A, WebM)",
                &["wav", "mp3", "ogg", "m4a", "webm"],
            )
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected audio location: {e}"))?;
    let db = state.inner().clone();
    let updated = run_blocking(move || db.set_page_audio(&id, &page_id, &path)).await?;
    Ok(Some(updated))
}

#[tauri::command]
async fn save_page_audio_bytes(
    state: State<'_, Database>,
    id: String,
    page_id: String,
    audio_base64: String,
) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || {
        let bytes = BASE64
            .decode(audio_base64.trim())
            .map_err(|_| "Could not decode recorded audio data.".to_string())?;
        db.set_page_audio_bytes(&id, &page_id, &bytes)
    })
    .await
}

#[tauri::command]
async fn remove_page_audio(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || db.remove_page_audio(&id, &page_id)).await
}

#[tauri::command]
async fn read_page_audio(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    run_blocking(move || db.read_page_audio_data_uri(&id, &page_id)).await
}

#[tauri::command]
async fn list_offline_voices() -> Result<Vec<tts::OfflineVoice>, String> {
    run_blocking(tts::list_offline_voices).await
}

#[tauri::command]
async fn generate_page_tts(
    state: State<'_, Database>,
    id: String,
    page_id: String,
    voice: Option<String>,
    rate: Option<i32>,
) -> Result<Page, String> {
    let db = state.inner().clone();
    run_blocking(move || {
        let book = db.get_book(&id)?;
        if book.book.is_sample {
            return Err("The sample book is read-only.".into());
        }
        let page = book
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .ok_or_else(|| "Page not found.".to_string())?;
        if publication::blank(&page.text) {
            return Err("This page is empty. Save story text before generating narration.".into());
        }
        let temp_wav =
            std::env::temp_dir().join(format!("pagemaster-tts-out-{}.wav", uuid::Uuid::new_v4()));
        let synth_res = tts::synthesize_to_wav(
            &page.text,
            voice.as_deref(),
            rate.unwrap_or(0),
            &temp_wav,
        );
        if let Err(e) = synth_res {
            let _ = std::fs::remove_file(&temp_wav);
            return Err(e);
        }
        let saved = db.set_page_audio(&id, &page_id, &temp_wav);
        let _ = std::fs::remove_file(&temp_wav);
        saved
    })
    .await
}

#[tauri::command]
async fn add_page(state: State<'_, Database>, id: String) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.add_page(&id)).await
}

#[tauri::command]
async fn delete_page(
    state: State<'_, Database>,
    id: String,
    page_id: String,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.delete_page(&id, &page_id)).await
}

#[tauri::command]
async fn reorder_page(
    state: State<'_, Database>,
    id: String,
    page_id: String,
    direction: String,
) -> Result<BookWithPages, String> {
    let db = state.inner().clone();
    run_blocking(move || db.reorder_page(&id, &page_id, &direction)).await
}

#[tauri::command]
async fn export_publication(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.json", sanitize_filename(&book.book.title));
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Export Pagemaster Backup (JSON)")
            .set_file_name(&default_name)
            .add_filter("Pagemaster Backup (JSON)", &["json"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.json")
        .to_string();
    run_blocking(move || publication::save_to_path(&book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn export_epub(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.epub", sanitize_filename(&book.book.title));
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Export EPUB eBook")
            .set_file_name(&default_name)
            .add_filter("EPUB eBook", &["epub"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.epub")
        .to_string();
    let db_for_export = state.inner().clone();
    run_blocking(move || export_epub::save_epub_to_path(&db_for_export, &book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn export_pdf(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.pdf", sanitize_filename(&book.book.title));
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Export PDF Book (8x8 in)")
            .set_file_name(&default_name)
            .add_filter("PDF Document", &["pdf"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.pdf")
        .to_string();
    let db_for_export = state.inner().clone();
    run_blocking(move || export_pdf::save_pdf_to_path(&db_for_export, &book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn import_publication(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
) -> Result<Option<BookWithPages>, String> {
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Import Pagemaster Backup")
            .add_filter("Pagemaster Backup (JSON)", &["json"])
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected file location: {e}"))?;
    let db = state.inner().clone();
    let imported = run_blocking(move || {
        let pub_data = publication::load_from_path(&path)?;
        db.import_publication(&pub_data)
    })
    .await?;
    Ok(Some(imported))
}

#[tauri::command]
async fn export_backup(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
    id: String,
) -> Result<Option<String>, String> {
    let db = state.inner().clone();
    let book = run_blocking(move || {
        let book = db.get_book(&id)?;
        let _ = publication::from_book(&book)?;
        Ok(book)
    })
    .await?;

    let default_name = format!("{}.pagemaster", sanitize_filename(&book.book.title));
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Export Pagemaster Backup")
            .set_file_name(&default_name)
            .add_filter("Pagemaster Backup (.pagemaster)", &["pagemaster"])
            .blocking_save_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not use the selected file location: {e}"))?;
    let display = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("book.pagemaster")
        .to_string();
    let db_for_export = state.inner().clone();
    run_blocking(move || backup::save_backup_to_path(&db_for_export, &book, &path)).await?;
    Ok(Some(display))
}

#[tauri::command]
async fn import_backup(
    app: tauri::AppHandle,
    window: tauri::Window,
    state: State<'_, Database>,
) -> Result<Option<BookWithPages>, String> {
    let selected = run_blocking(move || {
        Ok(app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Import Pagemaster Backup")
            .add_filter(
                "Pagemaster Backups (.pagemaster, .json)",
                &["pagemaster", "json"],
            )
            .blocking_pick_file())
    })
    .await?;

    let Some(file_path) = selected else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|e| format!("Could not open the selected file location: {e}"))?;
    let db = state.inner().clone();
    let imported = run_blocking(move || backup::import_backup_from_path(&db, &path)).await?;
    Ok(Some(imported))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(DirtyFlag::default())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("Could not resolve app data folder: {e}"))?;
            let path = db_path(&app_data_dir);
            let db = Database::open(&path)?;
            app.manage(db);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let dirty = window.state::<DirtyFlag>();
                if dirty.0.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("pagemaster://close-requested", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            set_dirty_state,
            confirm_close,
            list_books,
            get_book,
            create_book,
            delete_book,
            update_book,
            pick_cover_image,
            remove_cover_image,
            read_cover_image,
            save_page,
            pick_page_image,
            remove_page_image,
            read_page_image,
            pick_page_audio,
            save_page_audio_bytes,
            remove_page_audio,
            read_page_audio,
            list_offline_voices,
            generate_page_tts,
            add_page,
            delete_page,
            reorder_page,
            export_publication,
            export_epub,
            export_pdf,
            import_publication,
            export_backup,
            import_backup
        ])
        .run(tauri::generate_context!())
        .expect("error while running Pagemaster");
}
