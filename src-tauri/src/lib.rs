mod db;
mod models;
mod publication;

use db::db_path;
use models::{Book, BookWithPages, NewBookInput, Page};
use std::path::PathBuf;
use tauri::{Manager, State};

struct DbState {
    path: PathBuf,
}

#[tauri::command]
fn list_books(state: State<'_, DbState>) -> Result<Vec<Book>, String> {
    db::list_books(&state.path)
}

#[tauri::command]
fn get_book(state: State<'_, DbState>, id: String) -> Result<BookWithPages, String> {
    db::get_book(&state.path, &id)
}

#[tauri::command]
fn create_book(state: State<'_, DbState>, input: NewBookInput) -> Result<BookWithPages, String> {
    db::create_book(&state.path, &input)
}

#[tauri::command]
fn delete_book(state: State<'_, DbState>, id: String) -> Result<(), String> {
    db::delete_book(&state.path, &id)
}

#[tauri::command]
fn save_page_text(
    state: State<'_, DbState>,
    id: String,
    page_number: i64,
    original_text: String,
    text: String,
) -> Result<Page, String> {
    db::save_page_text(&state.path, &id, page_number, &original_text, &text)
}

#[tauri::command]
fn export_publication(
    app: tauri::AppHandle,
    state: State<'_, DbState>,
    id: String,
) -> Result<PathBuf, String> {
    let book = db::get_book(&state.path, &id)?;
    let downloads = app
        .path()
        .download_dir()
        .map_err(|e| format!("Could not resolve Downloads: {e}"))?;
    publication::save(&book, &downloads)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("Could not resolve app data folder: {e}"))?;
            let path = db_path(&app_data_dir);
            db::init_db(&path)?;
            app.manage(DbState { path });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_books,
            get_book,
            create_book,
            delete_book,
            save_page_text,
            export_publication
        ])
        .run(tauri::generate_context!())
        .expect("error while running Brave Book Maker");
}
