use std::sync::Once;

use proctal_core::contracts::{ProctalError, Result, SecretStore};

use crate::SECRET_SERVICE;

pub struct MacSecrets;

static INIT: Once = Once::new();

fn entry(account: &str) -> Result<keyring_core::Entry> {
    INIT.call_once(
        || match apple_native_keyring_store::keychain::Store::new() {
            Ok(store) => keyring_core::set_default_store(store),
            Err(e) => tracing::error!("keychain store init failed: {e}"),
        },
    );
    keyring_core::Entry::new(SECRET_SERVICE, account)
        .map_err(|e| ProctalError::Storage(e.to_string()))
}

impl SecretStore for MacSecrets {
    fn get(&self, account: &str) -> Result<Option<String>> {
        match entry(account)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(ProctalError::Storage(e.to_string())),
        }
    }

    fn set(&self, account: &str, value: Option<&str>) -> Result<()> {
        let e = entry(account)?;
        match value {
            Some(v) => e
                .set_password(v)
                .map_err(|e| ProctalError::Storage(e.to_string())),
            None => match e.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(ProctalError::Storage(e.to_string())),
            },
        }
    }
}
