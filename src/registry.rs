use std::{ffi::c_void, io, ptr};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::{
        HKEY, REG_DWORD, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY,
        RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    },
};

pub fn read_number(root: HKEY, path: &str, name: &str) -> io::Result<Option<u32>> {
    let bytes = read(root, path, name, RRF_RT_REG_DWORD)?;
    Ok(bytes
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes))
}

pub fn read_text(root: HKEY, path: &str, name: &str) -> io::Result<Option<String>> {
    let bytes = read(root, path, name, RRF_RT_REG_SZ)?;
    Ok(bytes.map(|bytes| {
        let (units, _) = bytes.as_chunks::<2>();
        let units: Vec<_> = units.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
        String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned()
    }))
}

pub fn read_binary(root: HKEY, path: &str, name: &str) -> io::Result<Option<Vec<u8>>> {
    read(root, path, name, RRF_RT_REG_BINARY)
}

pub fn write_number(root: HKEY, path: &str, name: &str, value: u32) -> io::Result<()> {
    write(root, path, name, REG_DWORD, &value.to_le_bytes())
}

pub fn write_text(root: HKEY, path: &str, name: &str, value: &str) -> io::Result<()> {
    let bytes: Vec<u8> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
    write(root, path, name, REG_SZ, &bytes)
}

pub fn delete(root: HKEY, path: &str, name: &str) -> io::Result<()> {
    let code = unsafe { RegDeleteKeyValueW(root, wide(path).as_ptr(), wide(name).as_ptr()) };
    if is_missing(code) {
        return Ok(());
    }
    check(code)
}

fn read(
    root: HKEY,
    path: &str,
    name: &str,
    kind: REG_ROUTINE_FLAGS,
) -> io::Result<Option<Vec<u8>>> {
    let mut buffer = vec![0u8; 2048];
    let mut size = buffer.len() as u32;
    let code = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            kind,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut size,
        )
    };
    if is_missing(code) {
        return Ok(None);
    }
    check(code)?;
    buffer.truncate(size as usize);
    Ok(Some(buffer))
}

pub fn write(
    root: HKEY,
    path: &str,
    name: &str,
    kind: REG_VALUE_TYPE,
    value: &[u8],
) -> io::Result<()> {
    check(unsafe {
        RegSetKeyValueW(
            root,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            kind,
            value.as_ptr().cast(),
            value.len() as u32,
        )
    })
}

fn is_missing(code: u32) -> bool {
    matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
pub mod testing {
    use super::wide;
    use uuid::Uuid;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};

    pub struct Scratch(pub String);

    impl Scratch {
        pub fn new() -> Self {
            Self(format!(r"Software\RemoteNestTest-{}", Uuid::new_v4()))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }
}
