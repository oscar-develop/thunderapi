//! Storage service: a thread of its own that does all the disk and keyring I/O.
//!
//! With a single thread the operations are applied in order, and a slow keyring (or one that asks
//! the user for permission) never freezes the interface or takes up a tokio thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use crate::collections::{CollectionEntry, Session};
use crate::error::{CoreError, UiError};
use crate::link::{Closed, Emitter, RequestId, UiLink, Waker, WorkerLink, link};
use crate::secrets::{Secret, SecretStore};
use crate::settings::Settings;
use crate::store::{self, Loaded};
use crate::text::{Lang, Text};

const SAVE_FAILED: Text = Text::new(
    "No se ha podido guardar",
    "No s'ha pogut desar",
    "Could not save",
);
const LOAD_FAILED: Text = Text::new(
    "No se ha podido leer la configuración",
    "No s'ha pogut llegir la configuració",
    "Could not read the settings",
);
const CORRUPT: Text = Text::new(
    "Un archivo de configuración estaba dañado y se ha apartado",
    "Un fitxer de configuració estava malmès i s'ha apartat",
    "A settings file was damaged and has been set aside",
);
const KEYRING_FAILED: Text = Text::new(
    "No se ha podido usar el llavero del sistema",
    "No s'ha pogut fer servir el clauer del sistema",
    "Could not use the system keyring",
);

#[derive(Debug)]
pub enum StorageCmd {
    /// `first_lang` is the language if no settings have been saved yet.
    Load {
        first_lang: Lang,
    },
    SaveSettings(Box<Settings>),
    SaveCollections(Vec<CollectionEntry>),
    SaveSession(Session),
    LoadSecret(String),
    /// `None` deletes it.
    SaveSecret(String, Option<Secret>),
}

#[derive(Debug)]
pub enum StorageEvt {
    Loaded {
        settings: Box<Settings>,
        collections: Vec<CollectionEntry>,
        session: Session,
    },
    Secret(String, Option<Secret>),
    Failed(UiError),
}

pub struct Storage {
    pub link: UiLink<StorageCmd, StorageEvt>,
    done: mpsc::Receiver<()>,
}

/// `%APPDATA%\ThunderAPI\config`, `~/.config/thunderapi` or `~/Library/Application Support/ThunderAPI`.
pub fn default_dir() -> Result<PathBuf, CoreError> {
    directories::ProjectDirs::from("", "", "ThunderAPI")
        .map(|d| d.config_dir().to_owned())
        .ok_or(CoreError::NoConfigDir)
}

impl Storage {
    pub fn start(
        dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
        waker: Waker,
    ) -> std::io::Result<Self> {
        let (ui, worker) = link(64, waker);
        let (done_tx, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("storage".into())
            .spawn(move || {
                Service { dir, secrets }.run(worker);
                let _ = done_tx.send(());
            })?;
        Ok(Self { link: ui, done })
    }

    /// Waits for pending writes, with a limit in case the keyring doesn't answer.
    pub fn shutdown(self, timeout: Duration) {
        drop(self.link);
        if self.done.recv_timeout(timeout) == Err(RecvTimeoutError::Timeout) {
            log::error!("storage did not finish in time");
        }
    }
}

struct Service {
    dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl Service {
    fn run(&self, mut worker: WorkerLink<StorageCmd, StorageEvt>) {
        let out = worker.emitter();
        while let Some(request) = worker.blocking_recv() {
            // If the interface is gone, the pending writes are still applied.
            let _ = self.handle(request.id, request.cmd, &out);
        }
    }

    fn load<T: serde::de::DeserializeOwned + Default>(
        &self,
        path: &Path,
        id: RequestId,
        out: &Emitter<StorageEvt>,
    ) -> Result<T, Closed> {
        match store::load_json::<T>(path) {
            Ok(Loaded::Ok(value)) => Ok(value),
            Ok(Loaded::Missing) => Ok(T::default()),
            Ok(Loaded::Corrupt { moved_to }) => {
                let error = UiError::new(CORRUPT, moved_to.display());
                out.blocking_send(id, StorageEvt::Failed(error))?;
                Ok(T::default())
            }
            Err(e) => {
                log::error!("{}: {e}", LOAD_FAILED.en);
                out.blocking_send(id, StorageEvt::Failed(UiError::new(LOAD_FAILED, e)))?;
                Ok(T::default())
            }
        }
    }

    fn save<T: serde::Serialize>(
        &self,
        path: &Path,
        data: &T,
        id: RequestId,
        out: &Emitter<StorageEvt>,
    ) -> Result<(), Closed> {
        match store::save_json(path, data) {
            Ok(()) => Ok(()),
            Err(e) => {
                log::error!("{}: {e}", SAVE_FAILED.en);
                out.blocking_send(id, StorageEvt::Failed(UiError::new(SAVE_FAILED, e)))
            }
        }
    }

    fn handle(
        &self,
        id: RequestId,
        cmd: StorageCmd,
        out: &Emitter<StorageEvt>,
    ) -> Result<(), Closed> {
        match cmd {
            StorageCmd::Load { first_lang } => {
                let settings = match store::load_json::<Settings>(&self.path("settings.json")) {
                    Ok(Loaded::Ok(s)) => s.sanitized(),
                    _ => {
                        let mut s = self.load::<Settings>(&self.path("settings.json"), id, out)?;
                        s.lang = first_lang;
                        s
                    }
                };
                let collections = self.load(&self.path("collections.json"), id, out)?;
                let session = self.load(&self.path("session.json"), id, out)?;
                out.blocking_send(
                    id,
                    StorageEvt::Loaded {
                        settings: Box::new(settings),
                        collections,
                        session,
                    },
                )
            }
            StorageCmd::SaveSettings(settings) => {
                self.save(&self.path("settings.json"), &settings, id, out)
            }
            StorageCmd::SaveCollections(collections) => {
                self.save(&self.path("collections.json"), &collections, id, out)
            }
            StorageCmd::SaveSession(session) => {
                self.save(&self.path("session.json"), &session, id, out)
            }
            StorageCmd::LoadSecret(key) => match self.secrets.get(&key) {
                Ok(value) => out.blocking_send(id, StorageEvt::Secret(key, value)),
                Err(e) => {
                    out.blocking_send(id, StorageEvt::Failed(UiError::new(KEYRING_FAILED, e)))
                }
            },
            StorageCmd::SaveSecret(key, value) => {
                let result = match &value {
                    Some(secret) => self.secrets.set(&key, secret),
                    None => self.secrets.delete(&key),
                };
                match result {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        out.blocking_send(id, StorageEvt::Failed(UiError::new(KEYRING_FAILED, e)))
                    }
                }
            }
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;
    use std::time::Instant;

    fn wait(storage: &mut Storage) -> StorageEvt {
        let limit = Instant::now() + Duration::from_secs(10);
        let mut got = None;
        while got.is_none() {
            assert!(Instant::now() < limit, "no answer from storage");
            storage.link.poll(Duration::ZERO, |e| got = Some(e.body));
            std::thread::sleep(Duration::from_millis(1));
        }
        got.unwrap()
    }

    fn start(dir: &Path, secrets: &Arc<MemoryStore>) -> Storage {
        Storage::start(dir.to_owned(), secrets.clone(), Arc::new(|| {})).unwrap()
    }

    #[test]
    fn collections_session_and_secrets_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let keyring = Arc::new(MemoryStore::default());
        let mut storage = start(dir.path(), &keyring);
        storage.link.send(StorageCmd::Load {
            first_lang: Lang::Ca,
        });
        let StorageEvt::Loaded {
            settings,
            collections,
            ..
        } = wait(&mut storage)
        else {
            panic!()
        };
        assert_eq!(settings.lang, Lang::Ca);
        assert!(collections.is_empty());

        let entry = CollectionEntry::new(PathBuf::from("/src/demo"));
        storage
            .link
            .send(StorageCmd::SaveCollections(vec![entry.clone()]));
        let session = Session {
            tabs: vec![entry.path.clone()],
            active: Some(0),
            ..Session::default()
        };
        storage.link.send(StorageCmd::SaveSession(session.clone()));
        storage.link.send(StorageCmd::SaveSecret(
            "https://host user".into(),
            Some(Secret::new("s3creto")),
        ));
        storage.shutdown(Duration::from_secs(10));
        assert!(
            !std::fs::read_to_string(dir.path().join("collections.json"))
                .unwrap()
                .contains("s3creto")
        );

        let mut other = start(dir.path(), &keyring);
        other.link.send(StorageCmd::Load {
            first_lang: Lang::Es,
        });
        let StorageEvt::Loaded {
            collections: loaded,
            session: restored,
            ..
        } = wait(&mut other)
        else {
            panic!()
        };
        assert_eq!(loaded, [entry]);
        assert_eq!(restored, session);
        other
            .link
            .send(StorageCmd::LoadSecret("https://host user".into()));
        let StorageEvt::Secret(_, Some(secret)) = wait(&mut other) else {
            panic!()
        };
        assert_eq!(secret.expose(), "s3creto");
    }

    #[test]
    fn corrupt_collections_are_reported_and_startup_continues() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("collections.json"), "basura").unwrap();
        let mut storage = start(dir.path(), &Arc::default());
        storage.link.send(StorageCmd::Load {
            first_lang: Lang::Es,
        });
        assert!(matches!(wait(&mut storage), StorageEvt::Failed(e) if e.title == CORRUPT));
        assert!(
            matches!(wait(&mut storage), StorageEvt::Loaded { collections, .. } if collections.is_empty())
        );
    }
}
