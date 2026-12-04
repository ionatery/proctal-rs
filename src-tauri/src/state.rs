use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use proctal_core::providers::DefaultProviderFactory;
use proctal_core::{AppPreferences, ProviderFactory};
use proctal_platform::Platform;
use tauri::{AppHandle, Manager};

use crate::m05_shim::Shim;
use crate::prefs;

pub struct AppState {
    pub platform: Platform,
    pub shim: Shim,
    pub factory: Arc<dyn ProviderFactory>,
    prefs: Mutex<AppPreferences>,
    prefs_path: PathBuf,
}

impl AppState {
    pub fn new(app: &AppHandle, platform: Platform) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = app.path().app_data_dir()?;
        let prefs_path = dir.join("prefs.json");
        let loaded = prefs::load(&prefs_path);
        let factory: Arc<dyn ProviderFactory> =
            Arc::new(DefaultProviderFactory::new(platform.secrets.clone())?);
        Ok(Self {
            shim: Shim::new(platform.clone(), factory.clone(), loaded.clone()),
            factory,
            platform,
            prefs: Mutex::new(loaded),
            prefs_path,
        })
    }

    pub fn prefs_snapshot(&self) -> AppPreferences {
        self.prefs.lock().unwrap().clone()
    }

    pub fn update_prefs(&self, p: AppPreferences) -> Result<AppPreferences, proctal_core::ProctalError> {
        let p = prefs::sanitize(p)?;
        prefs::save(&self.prefs_path, &p)?;
        *self.prefs.lock().unwrap() = p.clone();
        self.shim.set_prefs(p.clone());
        Ok(p)
    }

    pub fn reduce_transparency(&self) -> bool {
        self.platform.appearance.reduce_transparency()
    }
}
