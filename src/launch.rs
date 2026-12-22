use crate::{
    credentials::{self, Credential, Lifetime},
    profile::Profile,
    rdp,
};
use rust_i18n::t;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
};
use uuid::Uuid;

const HOSTS: &str = "TERMSRV/";
const BACKUPS: &str = "RemoteNest/original/";
const FILE_PREFIX: &str = "remotenest-";
const LOCK: &str = "remotenest.lock";

#[derive(Default)]
struct Active {
    leases: HashMap<String, usize>,
    files: HashSet<PathBuf>,
}

#[derive(Clone, Default)]
struct Sessions(Arc<Mutex<Active>>);

impl Sessions {
    fn lock(&self) -> MutexGuard<'_, Active> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn acquire(&self, target: &str, credential: &Credential) -> io::Result<()> {
        let leases = &mut self.lock().leases;
        if let Some(original) = credentials::read(target)?.filter(|found| !found.is_ours()) {
            credentials::write(&backup(target), &original)?;
        }
        credentials::write(target, credential)?;
        *leases.entry(target.to_owned()).or_default() += 1;
        Ok(())
    }

    fn is_leased(&self, target: &str) -> bool {
        self.lock().leases.contains_key(target)
    }

    fn release(&self, target: &str) {
        let leases = &mut self.lock().leases;
        let Some(holders) = leases.get_mut(target) else {
            return;
        };
        *holders -= 1;
        if *holders == 0 {
            leases.remove(target);
            let _ = restore(target);
        }
    }

    fn release_all(&self) {
        let mut active = self.lock();
        for (target, _) in active.leases.drain() {
            let _ = restore(&target);
        }
        for file in active.files.drain() {
            let _ = fs::remove_file(file);
        }
    }

    fn write_file(&self, file: &Path, content: &[u8]) -> io::Result<()> {
        self.lock().files.insert(file.to_owned());
        fs::write(file, content)
    }

    fn remove_file(&self, file: &Path) {
        if self.lock().files.remove(file) {
            let _ = fs::remove_file(file);
        }
    }
}

fn restore(target: &str) -> io::Result<()> {
    let backup = backup(target);
    if credentials::read(target)?.is_none_or(|current| current.is_ours()) {
        match credentials::read(&backup)? {
            Some(original) => credentials::write(target, &original)?,
            None => credentials::delete(target)?,
        }
    }
    credentials::delete(&backup)
}

fn backup(target: &str) -> String {
    format!("{BACKUPS}{target}")
}

fn recover(hosts: &str, dir: &Path) {
    let backups = credentials::list(&backup(hosts)).unwrap_or_default();
    let targets = credentials::list(hosts).unwrap_or_default();
    let backed_up = backups.iter().filter_map(|name| name.strip_prefix(BACKUPS));
    for target in backed_up.chain(targets.iter().map(String::as_str)) {
        let _ = restore(target);
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let id = name.to_str().and_then(|name| {
            let id = name.strip_prefix(FILE_PREFIX)?.strip_suffix(".rdp")?;
            Uuid::parse_str(id).ok()
        });
        if id.is_some() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn recover_if_alone(hosts: &str, dir: &Path) -> io::Result<File> {
    let lock = File::create(dir.join(LOCK))?;
    if lock.try_lock().is_ok() {
        recover(hosts, dir);
        lock.unlock()?;
    }
    lock.lock_shared()?;
    Ok(lock)
}

pub struct Launcher {
    client: PathBuf,
    sessions: Sessions,
    _lock: Option<File>,
}

impl Launcher {
    pub fn new(client: PathBuf) -> Self {
        Self {
            client,
            sessions: Sessions::default(),
            _lock: None,
        }
    }

    pub fn system() -> Self {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut launcher = Self::new(Path::new(&root).join(r"System32\mstsc.exe"));
        launcher._lock = recover_if_alone(HOSTS, &std::env::temp_dir()).ok();
        launcher
    }

    pub fn connect(
        &self,
        profile: &Profile,
        password: Option<&str>,
        verify_server: bool,
    ) -> Result<(), String> {
        profile.validate()?;
        let password = password.filter(|_| !profile.username.is_empty());
        let target = format!("{HOSTS}{}", profile.host.to_lowercase());
        let ask_password = password.is_none() && self.sessions.is_leased(&target);
        let target = password.map(|_| target);
        let file = std::env::temp_dir().join(format!("{FILE_PREFIX}{}.rdp", Uuid::new_v4()));

        self.sessions
            .write_file(
                &file,
                &rdp::encode(&rdp::build(profile, verify_server, ask_password)),
            )
            .map_err(|error| t!("error.prepare", error = error))?;
        if let (Some(target), Some(password)) = (&target, password) {
            let credential = Credential::new(&profile.username, password, Lifetime::Session);
            if let Err(error) = self.sessions.acquire(target, &credential) {
                self.sessions.remove_file(&file);
                return Err(t!("error.password_provide", error = error).into());
            }
        }

        let sessions = self.sessions.clone();
        let cleanup = move |file: &Path| {
            sessions.remove_file(file);
            if let Some(target) = &target {
                sessions.release(target);
            }
        };
        match Command::new(&self.client).arg(&file).spawn() {
            Ok(mut client) => {
                thread::spawn(move || {
                    let _ = client.wait();
                    cleanup(&file);
                });
                Ok(())
            }
            Err(error) => {
                cleanup(&file);
                Err(t!("error.start_client", error = error).into())
            }
        }
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        self.sessions.release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> String {
        format!("RemoteNestTest/{}", Uuid::new_v4())
    }

    fn ours(password: &str) -> Credential {
        Credential::new("user", password, Lifetime::Session)
    }

    #[test]
    fn credential_lives_until_the_last_holder_leaves() {
        let (sessions, target) = (Sessions::default(), target());
        sessions.acquire(&target, &ours("one")).unwrap();
        sessions.acquire(&target, &ours("two")).unwrap();
        sessions.release(&target);
        let current = credentials::read(&target).unwrap().unwrap();
        assert_eq!(current.password(), "two");
        sessions.release(&target);
        assert!(credentials::read(&target).unwrap().is_none());
    }

    #[test]
    fn foreign_credential_is_restored() {
        let (sessions, target) = (Sessions::default(), target());
        let foreign = ours("theirs").with_comment("other");
        credentials::write(&target, &foreign).unwrap();
        sessions.acquire(&target, &ours("mine")).unwrap();
        sessions.release_all();
        sessions.release(&target);
        assert!(credentials::read(&target).unwrap().unwrap() == foreign);
        assert!(credentials::read(&backup(&target)).unwrap().is_none());
        credentials::delete(&target).unwrap();
    }

    #[test]
    fn foreign_credential_survives_an_interrupted_session() {
        let target = target();
        let foreign = ours("theirs").with_comment("other");
        credentials::write(&target, &foreign).unwrap();
        Sessions::default().acquire(&target, &ours("mine")).unwrap();
        let sessions = Sessions::default();
        sessions.acquire(&target, &ours("mine")).unwrap();
        sessions.release(&target);
        assert!(credentials::read(&target).unwrap().unwrap() == foreign);
        credentials::delete(&target).unwrap();
    }

    #[test]
    fn interrupted_sessions_are_cleaned_up_at_start() {
        let hosts = format!("{}/", target());
        let dir = tempfile::tempdir().unwrap();
        let [known, unknown, other] = ["known", "unknown", "other"].map(|n| format!("{hosts}{n}"));
        let foreign = ours("theirs").with_comment("other");
        credentials::write(&known, &foreign).unwrap();
        credentials::write(&other, &foreign).unwrap();
        for target in [&known, &unknown] {
            Sessions::default().acquire(target, &ours("mine")).unwrap();
        }
        credentials::delete(&known).unwrap();
        let left = dir
            .path()
            .join(format!("remotenest-{}.rdp", Uuid::new_v4()));
        let unrelated = dir.path().join("remotenest-notes.rdp");
        fs::write(&left, "x").unwrap();
        fs::write(&unrelated, "x").unwrap();

        recover(&hosts, dir.path());
        assert!(credentials::read(&known).unwrap().unwrap() == foreign);
        assert!(credentials::read(&backup(&known)).unwrap().is_none());
        assert!(credentials::read(&unknown).unwrap().is_none());
        assert!(credentials::read(&other).unwrap().unwrap() == foreign);
        assert!(!left.exists() && unrelated.exists());
        credentials::delete(&known).unwrap();
        credentials::delete(&other).unwrap();
    }

    #[test]
    fn sessions_of_another_running_copy_are_left_alone() {
        let hosts = format!("{}/", target());
        let dir = tempfile::tempdir().unwrap();
        let target = format!("{hosts}host");
        let first = recover_if_alone(&hosts, dir.path()).unwrap();
        Sessions::default().acquire(&target, &ours("mine")).unwrap();
        let second = recover_if_alone(&hosts, dir.path()).unwrap();
        assert!(credentials::read(&target).unwrap().is_some());
        drop((first, second));
        recover_if_alone(&hosts, dir.path()).unwrap();
        assert!(credentials::read(&target).unwrap().is_none());
    }

    #[test]
    fn asks_for_a_password_while_the_host_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let client = dir.path().join("client.cmd");
        let copy = dir.path().join("copy.rdp");
        let part = dir.path().join("part.rdp");
        let script =
            "@copy /y \"%~1\" \"%~dp0part.rdp\" >nul\r\n@ren \"%~dp0part.rdp\" copy.rdp\r\n";
        fs::write(&client, script).unwrap();
        let profile = Profile {
            name: "Test".into(),
            host: format!("remotenesttest-{}", Uuid::new_v4()),
            ..Default::default()
        };
        let launcher = Launcher::new(client);
        for in_use in [false, true] {
            if in_use {
                let target = format!("{HOSTS}{}", profile.host);
                launcher.sessions.lock().leases.insert(target, 1);
            }
            launcher.connect(&profile, None, true).unwrap();
            let start = std::time::Instant::now();
            while !copy.exists() && start.elapsed().as_secs() < 20 {
                thread::sleep(std::time::Duration::from_millis(20));
            }
            let expected = rdp::encode(&rdp::build(&profile, true, in_use));
            assert!(fs::read(&copy).unwrap() == expected);
            fs::remove_file(&copy).unwrap();
            assert!(!part.exists());
        }
    }

    #[test]
    fn credential_replaced_between_two_sessions_is_kept() {
        let (sessions, target) = (Sessions::default(), target());
        assert!(!sessions.is_leased(&target));
        sessions.acquire(&target, &ours("one")).unwrap();
        assert!(sessions.is_leased(&target));
        let newer = ours("newer").with_comment("other");
        credentials::write(&target, &newer).unwrap();
        sessions.acquire(&target, &ours("two")).unwrap();
        sessions.release(&target);
        sessions.release(&target);
        assert!(credentials::read(&target).unwrap().unwrap() == newer);
        credentials::delete(&target).unwrap();
    }

    #[test]
    fn credential_replaced_during_a_session_is_kept() {
        let (sessions, target) = (Sessions::default(), target());
        sessions.acquire(&target, &ours("mine")).unwrap();
        let newer = ours("newer").with_comment("other");
        credentials::write(&target, &newer).unwrap();
        sessions.release(&target);
        assert!(credentials::read(&target).unwrap().unwrap() == newer);
        credentials::delete(&target).unwrap();
    }

    #[test]
    fn closing_removes_session_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.rdp");
        let sessions = Sessions::default();
        sessions.write_file(&file, b"x").unwrap();
        sessions.release_all();
        assert!(!file.exists());
    }

    #[test]
    fn failed_start_reports_and_cleans_up() {
        let host = format!("test-{}", Uuid::new_v4());
        let profile = Profile {
            name: "Test".into(),
            host: host.clone(),
            username: "user".into(),
            ..Default::default()
        };
        let launcher = Launcher::new(r"C:\missing\client.exe".into());
        assert!(launcher.connect(&profile, Some("secret"), true).is_err());
        assert!(
            credentials::read(&format!("TERMSRV/{host}"))
                .unwrap()
                .is_none()
        );
    }
}
