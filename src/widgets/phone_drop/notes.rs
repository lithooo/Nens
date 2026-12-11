use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::notes_file_path;
use crate::logger;

const MAX_QUICK_NOTE_CHARS: usize = 16_384;
const MAX_ITEM_TEXT_CHARS: usize = 512;
const MAX_ITEMS_TOTAL: usize = 250;
const TOMBSTONE_RETENTION_MS: u64 = 30 * 24 * 3600 * 1000;

static NOTES_STORE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static NOTES_UI_DIRTY: AtomicBool = AtomicBool::new(false);
static NEXT_NOTE_ID_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn mark_notes_ui_dirty() {
    NOTES_UI_DIRTY.store(true, Ordering::Release);
}

pub fn take_notes_ui_dirty() -> bool {
    NOTES_UI_DIRTY.swap(false, Ordering::AcqRel)
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn generate_note_item_id() -> String {
    let ts = now_epoch_ms();
    let seq = NEXT_NOTE_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("n_{ts}_{seq}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteChecklistItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub checked: bool,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotesDocument {
    #[serde(default)]
    pub quick_note: String,
    #[serde(default)]
    pub quick_note_updated_at: u64,
    #[serde(default)]
    pub items: Vec<NoteChecklistItem>,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NotesIncomingPayload {
    #[serde(default)]
    pub quick_note: Option<String>,
    #[serde(default)]
    pub quick_note_updated_at: Option<u64>,
    #[serde(default)]
    pub items: Option<Vec<NoteChecklistItem>>,
    #[serde(default)]
    pub deleted_ids: Option<Vec<String>>,
    #[serde(default)]
    pub updated_at: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NotesResponsePayload {
    pub ok: bool,
    pub quick_note: String,
    pub quick_note_updated_at: u64,
    pub items: Vec<NoteChecklistItem>,
    pub deleted_ids: Vec<String>,
    pub updated_at: u64,
}

fn clamp_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

pub fn load_notes_doc_at(path: &Path) -> NotesDocument {
    let Ok(raw) = fs::read_to_string(path) else {
        return NotesDocument::default();
    };
    serde_json::from_str::<NotesDocument>(&raw).unwrap_or_default()
}

pub fn save_notes_doc_at(path: &Path, doc: &NotesDocument) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, &json).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&tmp);
    }
    fs::write(path, json).map_err(|e| format!("Failed writing notes.json: {e}"))
}

pub fn merge_notes_docs(local: &mut NotesDocument, incoming: NotesIncomingPayload, now_ms: u64) {
    let incoming_doc_ts = incoming.updated_at.unwrap_or(0);
    if let Some(qn) = incoming.quick_note {
        let qn_ts = incoming
            .quick_note_updated_at
            .filter(|&t| t > 0)
            .unwrap_or_else(|| if incoming_doc_ts > 0 { incoming_doc_ts } else { now_ms });
        if qn_ts >= local.quick_note_updated_at {
            local.quick_note = clamp_chars(&qn, MAX_QUICK_NOTE_CHARS);
            local.quick_note_updated_at = qn_ts;
        }
    }

    let mut by_id: HashMap<String, NoteChecklistItem> = HashMap::with_capacity(local.items.len());
    let mut order: Vec<String> = Vec::with_capacity(local.items.len());
    for item in local.items.drain(..) {
        if item.id.trim().is_empty() {
            continue;
        }
        if !by_id.contains_key(&item.id) {
            order.push(item.id.clone());
        }
        by_id.insert(item.id.clone(), item);
    }

    if let Some(inc_items) = incoming.items {
        for mut inc in inc_items {
            let id = inc.id.trim().to_string();
            if id.is_empty() {
                continue;
            }
            inc.id = id.clone();
            inc.text = clamp_chars(inc.text.trim(), MAX_ITEM_TEXT_CHARS);
            if inc.updated_at == 0 {
                inc.updated_at = if incoming_doc_ts > 0 { incoming_doc_ts } else { now_ms };
            }
            if inc.text.is_empty() && !inc.deleted {
                continue;
            }
            match by_id.get_mut(&id) {
                Some(existing) => {
                    if inc.updated_at >= existing.updated_at {
                        *existing = inc;
                    }
                }
                None => {
                    order.push(id.clone());
                    by_id.insert(id, inc);
                }
            }
        }
    }

    if let Some(del_ids) = incoming.deleted_ids {
        let del_ts = if incoming_doc_ts > 0 { incoming_doc_ts } else { now_ms };
        for raw_id in del_ids {
            let id = raw_id.trim();
            if id.is_empty() {
                continue;
            }
            if let Some(existing) = by_id.get_mut(id) {
                if del_ts >= existing.updated_at {
                    existing.deleted = true;
                    existing.updated_at = del_ts;
                }
            } else {
                order.push(id.to_string());
                by_id.insert(
                    id.to_string(),
                    NoteChecklistItem {
                        id: id.to_string(),
                        text: String::new(),
                        checked: false,
                        updated_at: del_ts,
                        deleted: true,
                    },
                );
            }
        }
    }

    let cutoff = now_ms.saturating_sub(TOMBSTONE_RETENTION_MS);
    let mut merged = Vec::with_capacity(order.len());
    for id in order {
        if let Some(item) = by_id.remove(&id) {
            if item.deleted && item.updated_at > 0 && item.updated_at < cutoff {
                continue;
            }
            merged.push(item);
        }
    }
    merged.truncate(MAX_ITEMS_TOTAL);
    local.items = merged;

    let max_item_ts = local.items.iter().map(|i| i.updated_at).max().unwrap_or(0);
    local.updated_at = local
        .updated_at
        .max(local.quick_note_updated_at)
        .max(max_item_ts)
        .max(incoming_doc_ts);
}

pub fn doc_to_response(doc: &NotesDocument) -> NotesResponsePayload {
    let items: Vec<NoteChecklistItem> = doc
        .items
        .iter()
        .filter(|i| !i.deleted)
        .cloned()
        .collect();
    let deleted_ids: Vec<String> = doc
        .items
        .iter()
        .filter(|i| i.deleted)
        .map(|i| i.id.clone())
        .collect();
    NotesResponsePayload {
        ok: true,
        quick_note: doc.quick_note.clone(),
        quick_note_updated_at: doc.quick_note_updated_at,
        items,
        deleted_ids,
        updated_at: doc.updated_at,
    }
}

fn with_store_lock<T>(f: impl FnOnce() -> T) -> T {
    let lock = NOTES_STORE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock();
    f()
}

pub fn load_notes_doc() -> NotesDocument {
    with_store_lock(|| load_notes_doc_at(&notes_file_path()))
}

pub fn get_notes_response() -> NotesResponsePayload {
    let doc = load_notes_doc();
    doc_to_response(&doc)
}

pub fn merge_and_save_notes(incoming: NotesIncomingPayload) -> Result<NotesResponsePayload, String> {
    let resp = with_store_lock(|| -> Result<NotesResponsePayload, String> {
        let path = notes_file_path();
        let mut doc = load_notes_doc_at(&path);
        merge_notes_docs(&mut doc, incoming, now_epoch_ms());
        save_notes_doc_at(&path, &doc)?;
        Ok(doc_to_response(&doc))
    })?;
    mark_notes_ui_dirty();
    logger::info(&format!(
        "[notes] merged & saved ({} active items, updated_at={})",
        resp.items.len(),
        resp.updated_at
    ));
    Ok(resp)
}

pub fn add_local_note_item(text: &str) -> Result<NotesDocument, String> {
    let clean = clamp_chars(text.trim(), MAX_ITEM_TEXT_CHARS);
    if clean.is_empty() {
        return Err("Note item cannot be empty".into());
    }
    let ts = now_epoch_ms();
    with_store_lock(|| {
        let path = notes_file_path();
        let mut doc = load_notes_doc_at(&path);
        doc.items.insert(
            0,
            NoteChecklistItem {
                id: generate_note_item_id(),
                text: clean,
                checked: false,
                updated_at: ts,
                deleted: false,
            },
        );
        doc.items.truncate(MAX_ITEMS_TOTAL);
        doc.updated_at = doc.updated_at.max(ts);
        save_notes_doc_at(&path, &doc)?;
        Ok(doc)
    })
}

pub fn toggle_local_note_item(id: &str) -> Result<NotesDocument, String> {
    let ts = now_epoch_ms();
    with_store_lock(|| {
        let path = notes_file_path();
        let mut doc = load_notes_doc_at(&path);
        if let Some(item) = doc.items.iter_mut().find(|i| i.id == id && !i.deleted) {
            item.checked = !item.checked;
            item.updated_at = ts;
            doc.updated_at = doc.updated_at.max(ts);
            save_notes_doc_at(&path, &doc)?;
        }
        Ok(doc)
    })
}

pub fn delete_local_note_item(id: &str) -> Result<NotesDocument, String> {
    let ts = now_epoch_ms();
    with_store_lock(|| {
        let path = notes_file_path();
        let mut doc = load_notes_doc_at(&path);
        if let Some(item) = doc.items.iter_mut().find(|i| i.id == id) {
            item.deleted = true;
            item.updated_at = ts;
            doc.updated_at = doc.updated_at.max(ts);
            save_notes_doc_at(&path, &doc)?;
        }
        Ok(doc)
    })
}

pub fn clear_checked_note_items() -> Result<NotesDocument, String> {
    let ts = now_epoch_ms();
    with_store_lock(|| {
        let path = notes_file_path();
        let mut doc = load_notes_doc_at(&path);
        let mut changed = false;
        for item in &mut doc.items {
            if item.checked && !item.deleted {
                item.deleted = true;
                item.updated_at = ts;
                changed = true;
            }
        }
        if changed {
            doc.updated_at = doc.updated_at.max(ts);
            save_notes_doc_at(&path, &doc)?;
        }
        Ok(doc)
    })
}

pub fn set_local_quick_note(text: &str) -> Result<NotesDocument, String> {
    let ts = now_epoch_ms();
    let clean = clamp_chars(text, MAX_QUICK_NOTE_CHARS);
    with_store_lock(|| {
        let path = notes_file_path();
        let mut doc = load_notes_doc_at(&path);
        doc.quick_note = clean;
        doc.quick_note_updated_at = ts;
        doc.updated_at = doc.updated_at.max(ts);
        save_notes_doc_at(&path, &doc)?;
        Ok(doc)
    })
}
