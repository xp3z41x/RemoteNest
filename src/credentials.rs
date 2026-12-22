use crate::registry::wide;
use std::{io, ptr, slice};
use windows_sys::Win32::{
    Foundation::ERROR_NOT_FOUND,
    Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW,
        CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW,
    },
};

const APP_TAG: &str = "RemoteNest";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifetime {
    Session,
    Permanent,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    username: String,
    secret: Vec<u8>,
    comment: String,
    persist: u32,
}

impl Credential {
    pub fn new(username: &str, password: &str, lifetime: Lifetime) -> Self {
        Self {
            username: username.to_owned(),
            secret: password.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            comment: APP_TAG.to_owned(),
            persist: match lifetime {
                Lifetime::Session => CRED_PERSIST_SESSION,
                Lifetime::Permanent => CRED_PERSIST_LOCAL_MACHINE,
            },
        }
    }

    #[cfg(test)]
    pub fn with_comment(self, comment: &str) -> Self {
        Self {
            comment: comment.to_owned(),
            ..self
        }
    }

    pub fn password(&self) -> String {
        let units: Vec<u16> = self
            .secret
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        String::from_utf16_lossy(&units)
    }

    pub fn is_ours(&self) -> bool {
        self.comment == APP_TAG
    }
}

pub fn read(target: &str) -> io::Result<Option<Credential>> {
    let target = wide(target);
    let mut raw: *mut CREDENTIALW = ptr::null_mut();
    unsafe {
        if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) == 0 {
            return none_if_missing();
        }
        let source = &*raw;
        let credential = Credential {
            username: from_wide(source.UserName),
            secret: if source.CredentialBlob.is_null() {
                Vec::new()
            } else {
                slice::from_raw_parts(source.CredentialBlob, source.CredentialBlobSize as usize)
                    .to_vec()
            },
            comment: from_wide(source.Comment),
            persist: source.Persist,
        };
        CredFree(raw.cast());
        Ok(Some(credential))
    }
}

pub fn write(target: &str, credential: &Credential) -> io::Result<()> {
    let mut target = wide(target);
    let mut username = wide(&credential.username);
    let mut comment = wide(&credential.comment);
    let mut secret = credential.secret.clone();
    let raw = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        UserName: username.as_mut_ptr(),
        Comment: comment.as_mut_ptr(),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_mut_ptr(),
        Persist: credential.persist,
        ..Default::default()
    };
    if unsafe { CredWriteW(&raw, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn delete(target: &str) -> io::Result<()> {
    let target = wide(target);
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        return none_if_missing::<()>().map(|_| ());
    }
    Ok(())
}

pub fn list(prefix: &str) -> io::Result<Vec<String>> {
    let filter = wide(&format!("{prefix}*"));
    let mut count = 0;
    let mut raw: *mut *mut CREDENTIALW = ptr::null_mut();
    unsafe {
        if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut raw) == 0 {
            return none_if_missing().map(Option::unwrap_or_default);
        }
        let names = slice::from_raw_parts(raw, count as usize)
            .iter()
            .map(|&credential| from_wide((*credential).TargetName))
            .collect();
        CredFree(raw.cast());
        Ok(names)
    }
}

fn none_if_missing<T>() -> io::Result<Option<T>> {
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
        Ok(None)
    } else {
        Err(error)
    }
}

unsafe fn from_wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    unsafe {
        let length = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(text, length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn stores_reads_and_deletes() {
        let target = format!("RemoteNestTest/{}", Uuid::new_v4());
        assert!(read(&target).unwrap().is_none());
        let credential = Credential::new("CORP\\ana", "sénha \"x\" 🔑", Lifetime::Session);
        write(&target, &credential).unwrap();
        let stored = read(&target).unwrap().unwrap();
        assert!(stored == credential);
        assert!(stored.is_ours());
        assert_eq!(stored.password(), "sénha \"x\" 🔑");
        delete(&target).unwrap();
        delete(&target).unwrap();
        assert!(read(&target).unwrap().is_none());
    }
}
