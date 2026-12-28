//! The Horizon glue: shared runtime state behind a lock, and the file
//! read/write helpers on the mod's checked roots.

use std::sync::{Mutex, OnceLock, RwLock};

use crate::core::{self, Database};
use mod_api::{ConfigPath, ServerHost};

/// The mod id; also the checked file roots' folder (`ruperms/…`).
pub(crate) const MOD_ID: &str = "ruperms";
/// The handler id this mod provides (server.properties `permission-handler`).
pub(crate) const HANDLER_ID: &str = "ruperms:handler";
/// The Boolean node that gates RuPerms' own admin usages.
pub(crate) const ADMIN_NODE: &str = "ruperms.admin";
/// The server's permission database, under the world's mod data root.
pub(crate) const DATABASE_FILE: &str = "ruperms/database.json";
/// The config file paths as the config hooks name them.
pub(crate) const CONFIG_FILE: &str = "ruperms/config.toml";
pub(crate) const GROUPS_FILE: &str = "ruperms/groups.toml";

/// The engine state one server (or game process) holds.
pub(crate) struct Engine {
    pub db: Database,
    pub config: core::Config,
    /// Whether `database.json` was read (a query before it fails closed).
    pub loaded: bool,
    /// Whether an in-memory mutation still needs a write.
    pub dirty: bool,
}

impl Engine {
    fn fresh() -> Self {
        Self {
            db: Database::new(),
            config: core::Config::default(),
            loaded: false,
            dirty: false,
        }
    }
}

/// The shared engine handle. All game hooks run on the server thread, but the
/// completion providers may run elsewhere, so the lock guards everything.
pub(crate) fn engine() -> &'static RwLock<Engine> {
    static ENGINE: OnceLock<RwLock<Engine>> = OnceLock::new();
    ENGINE.get_or_init(|| RwLock::new(Engine::fresh()))
}

/// The last `groups.toml` text the config hooks saw (for `/rup import`).
pub(crate) fn groups_toml_text() -> &'static Mutex<Option<String>> {
    static TEXT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    TEXT.get_or_init(|| Mutex::new(None))
}

/// Reads the lock, poisoning-tolerant.
pub(crate) fn read<R>(f: impl FnOnce(&Engine) -> R) -> R {
    let guard = engine().read().unwrap_or_else(|e| e.into_inner());
    f(&guard)
}

/// Writes the lock, poisoning-tolerant.
pub(crate) fn write<R>(f: impl FnOnce(&mut Engine) -> R) -> R {
    let mut guard = engine().write().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// A UUID as our storage key: plain lowercase hex (32 digits).
pub(crate) fn uuid_key(uuid: u128) -> String {
    format!("{:032x}", uuid)
}

/// The storage key back as a UUID, for resend and player lookups.
pub(crate) fn uuid_of(key: &str) -> Option<u128> {
    if key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
        u128::from_str_radix(key, 16).ok()
    } else {
        None
    }
}

/// Reads a text file from the world's mod data root.
pub(crate) fn read_data_text(host: &dyn ServerHost, file: &str) -> Option<String> {
    let path = ConfigPath::new(file).ok()?;
    let bytes = host.world_data_files().read(&path).ok()?;
    String::from_utf8(bytes).ok()
}

/// The shipped `config.toml` text (used when the file is missing).
pub(crate) fn default_config_toml() -> &'static str {
    crate::core::DEFAULT_CONFIG_TOML
}

/// The shipped `groups.toml` text (used when the file is missing).
pub(crate) fn default_groups_toml() -> &'static str {
    crate::core::DEFAULT_GROUPS_TOML
}

/// Writes a text file to the world's mod data root.
pub(crate) fn write_data_text(host: &dyn ServerHost, file: &str, text: &str) -> Result<(), String> {
    let path =
        ConfigPath::new(file).map_err(|_| format!("invalid data file path '{}'", file))?;
    host.world_data_files()
        .write(&path, text.as_bytes())
        .map_err(|e| format!("cannot write '{}': {}", file, e))
}

/// Loads (or re-reads) the database from `database.json`, seeding groups from
/// the stored `groups.toml` text on a fresh install. Keeps the current state
/// on a parse error so a typo never wipes the permissions.
pub(crate) fn load_database(host: &dyn ServerHost) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    let groups_text = groups_toml_text()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    write(|state| {
        let text = read_data_text(host, DATABASE_FILE);
        let db = match text.as_deref() {
            Some(text) if !text.trim().is_empty() => {
                match core::json::parse(text).and_then(|value| core::store::from_json(&value)) {
                    Ok(db) => {
                        notes.push(format!("loaded {} from the world data", DATABASE_FILE));
                        db
                    }
                    Err(e) => {
                        notes.push(format!(
                            "'{}' does not parse ({}); keeping the in-memory state",
                            DATABASE_FILE, e
                        ));
                        state.db.clone()
                    }
                }
            }
            _ => {
                notes.push(format!("no '{}' yet; starting fresh", DATABASE_FILE));
                let mut db = Database::new();
                if let Some(groups_text) = groups_text.as_deref() {
                    match core::defaults::import_groups(&mut db, groups_text) {
                        Ok(added) if !added.is_empty() => {
                            notes.push(format!(
                                "seeded groups from groups.toml: {}",
                                added.join(", ")
                            ));
                        }
                        Err(e) => notes.push(format!("groups.toml import refused: {}", e)),
                        _ => {}
                    }
                }
                state.dirty = true;
                db
            }
        };
        state.db = db;
        state.loaded = true;
    });
    notes
}

/// Saves the database when it changed; returns the lines worth logging.
pub(crate) fn save_database(host: &dyn ServerHost) -> Option<String> {
    let text = read(|state| {
        if state.dirty {
            Some(core::store::to_json(&state.db).to_string_compact())
        } else {
            None
        }
    });
    let text = text?;
    match write_data_text(host, DATABASE_FILE, &text) {
        Ok(()) => {
            write(|state| state.dirty = false);
            Some(format!("saved {}", DATABASE_FILE))
        }
        Err(e) => Some(e),
    }
}

/// Re-imports groups that `groups.toml` defines but the database lacks.
pub(crate) fn import_from_groups_toml() -> Vec<String> {
    let text = groups_toml_text()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(text) = text else {
        return vec!["groups.toml has not been read yet".to_owned()];
    };
    write(|state| {
        match core::defaults::import_groups(&mut state.db, &text) {
            Ok(added) if added.is_empty() => {
                vec!["every group from groups.toml already exists".to_owned()]
            }
            Ok(added) => {
                state.dirty = true;
                vec![format!("imported groups: {}", added.join(", "))]
            }
            Err(e) => vec![format!("groups.toml import refused: {}", e)],
        }
    })
}
