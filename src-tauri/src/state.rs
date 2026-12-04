//! Shared app state: the engine, the core stores, and the watch senders that feed them.

use std::sync::{Arc, Mutex};

use proctal_core::engine::Engine;
use proctal_core::providers::DefaultProviderFactory;
use proctal_core::store::{DocumentsStore, HistoryStore, PrefsStore};
use proctal_core::{
    AppPreferences, ContextDocument, EngineDeps, ProctalError, ProviderFactory, UserAction,
};
use proctal_platform::Platform;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

use crate::hub::Hub;

pub struct AppState {
    pub platform: Platform,
    pub factory: Arc<dyn ProviderFactory>,
    pub engine: Engine,
    pub hub: Arc<Hub>,
    pub history: Arc<HistoryStore>,
    documents: DocumentsStore,
    docs_tx: watch::Sender<Vec<ContextDocument>>,
    prefs: PrefsStore,
    prefs_tx: watch::Sender<AppPreferences>,
    /// Serialises read-modify-write on the documents file.
    docs_gate: Mutex<()>,
    /// Serialises prefs saves (hotkey re-registration plus the file write).
    pub prefs_gate: Mutex<()>,
}

impl AppState {
    pub fn new(app: &AppHandle, platform: Platform) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = app.path().app_data_dir()?;
        let prefs = PrefsStore::new(&dir);
        let documents = DocumentsStore::new(&dir);
        let history = Arc::new(HistoryStore::new(&dir));
        let loaded = prefs.load()?;
        let docs = documents.load()?;
        let factory: Arc<dyn ProviderFactory> =
            Arc::new(DefaultProviderFactory::new(platform.secrets.clone())?);
        let (prefs_tx, prefs_rx) = watch::channel(loaded);
        let (docs_tx, docs_rx) = watch::channel(docs);

        // `Engine::new` spawns its actor on the current tokio runtime.
        let _enter = tauri::async_runtime::handle().inner().enter();
        let (engine, outputs) = Engine::new(EngineDeps {
            audio: platform.audio.clone(),
            providers: factory.clone(),
            history: history.clone(),
            prefs: prefs_rx,
            documents: docs_rx,
        });
        let hub = Hub::start(app.clone(), outputs);
        Ok(Self {
            platform,
            factory,
            engine,
            hub,
            history,
            documents,
            docs_tx,
            prefs,
            prefs_tx,
            docs_gate: Mutex::new(()),
            prefs_gate: Mutex::new(()),
        })
    }

    pub fn prefs_snapshot(&self) -> AppPreferences {
        self.prefs_tx.borrow().clone()
    }

    pub fn perform(&self, action: UserAction) {
        self.engine.perform(action);
    }

    /// Validates, persists and publishes preferences. The caller re-registers hotkeys first
    /// (so a conflict rejects the whole save).
    pub fn save_prefs(&self, p: AppPreferences) -> Result<AppPreferences, ProctalError> {
        let p = sanitize_prefs(p)?;
        self.prefs.save(&p)?;
        self.prefs_tx.send_replace(p.clone());
        Ok(p)
    }

    pub fn list_documents(&self) -> Result<Vec<ContextDocument>, ProctalError> {
        self.documents.load()
    }

    /// Applies `f` to the stored documents (it returns the new list from the store), then
    /// publishes the result to the engine.
    pub fn with_documents<T>(
        &self,
        f: impl FnOnce(&DocumentsStore) -> Result<(Vec<ContextDocument>, T), ProctalError>,
    ) -> Result<T, ProctalError> {
        let _g = self.docs_gate.lock().unwrap_or_else(|p| p.into_inner());
        let (docs, out) = f(&self.documents)?;
        self.docs_tx.send_replace(docs);
        Ok(out)
    }

    pub fn reduce_transparency(&self) -> bool {
        self.platform.appearance.reduce_transparency()
    }
}

/// Validates and normalises preferences coming from the UI.
pub fn sanitize_prefs(mut p: AppPreferences) -> Result<AppPreferences, ProctalError> {
    p.answer_font_px = p.answer_font_px.clamp(13, 24);
    for field in [&mut p.endpoint, &mut p.transcribe_endpoint] {
        let trimmed = field.trim().to_owned();
        if !trimmed.is_empty() {
            proctal_core::endpoint::validate_endpoint(&trimmed)
                .map_err(|e| ProctalError::InvalidEndpoint(e.to_string()))?;
        }
        *field = trimmed;
    }
    Ok(p)
}
