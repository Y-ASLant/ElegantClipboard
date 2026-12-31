use super::to_wide;
use anyhow::{Result, bail};
use windows::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
            REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumValueW,
            RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
    },
    core::{PCWSTR, PWSTR, w},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Value {
    pub kind: REG_VALUE_TYPE,
    pub bytes: Vec<u8>,
}

impl Value {
    pub(super) fn string(&self) -> Option<String> {
        if self.kind != REG_SZ || !self.bytes.len().is_multiple_of(2) {
            return None;
        }
        let mut units: Vec<_> = self
            .bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        if units.last() == Some(&0) {
            units.pop();
        }
        if units.contains(&0) {
            return None;
        }
        String::from_utf16(&units).ok()
    }
}

pub(super) struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn check(status: WIN32_ERROR, operation: &str) -> Result<()> {
    if status != ERROR_SUCCESS {
        bail!("{operation}失败：Windows 错误 {}", status.0);
    }
    Ok(())
}

impl Key {
    pub(super) fn open(path: &str, write: bool) -> Result<Option<Self>> {
        let path = to_wide(path);
        let mut key = HKEY(std::ptr::null_mut());
        let status = if write {
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(path.as_ptr()),
                    None,
                    w!(""),
                    REG_OPTION_NON_VOLATILE,
                    KEY_QUERY_VALUE | KEY_SET_VALUE,
                    None,
                    &mut key,
                    None,
                )
            }
        } else {
            unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(path.as_ptr()),
                    None,
                    KEY_QUERY_VALUE,
                    &mut key,
                )
            }
        };
        if status == ERROR_FILE_NOT_FOUND && !write {
            return Ok(None);
        }
        check(status, "打开开机启动设置")?;
        Ok(Some(Self(key)))
    }

    // Snapshot before deleting anything: enumeration indices change on deletion.
    pub(super) fn startup_names(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        let mut buffer = [0u16; 64];
        for index in 0.. {
            let mut len = buffer.len() as u32;
            let status = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            match status {
                ERROR_NO_MORE_ITEMS => break,
                ERROR_MORE_DATA => continue, // Longer than any name we generate.
                _ => check(status, "枚举开机启动项")?,
            }
            if let Ok(name) = String::from_utf16(&buffer[..len as usize])
                && super::is_startup_name(&name)
            {
                names.push(name);
            }
        }
        Ok(names)
    }

    pub(super) fn read(&self, name: &str) -> Result<Option<Value>> {
        let name = to_wide(name);
        let mut kind = REG_VALUE_TYPE(0);
        let mut size = 0;
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status, "读取开机启动设置")?;
        if size > 1024 * 1024 {
            bail!("开机启动设置过大");
        }
        let mut bytes = vec![0; size as usize];
        check(
            unsafe {
                RegQueryValueExW(
                    self.0,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut kind),
                    Some(bytes.as_mut_ptr()),
                    Some(&mut size),
                )
            },
            "读取开机启动命令",
        )?;
        bytes.truncate(size as usize);
        Ok(Some(Value { kind, bytes }))
    }

    pub(super) fn write_verified(&self, name: &str, value: &Value) -> Result<()> {
        let wide = to_wide(name);
        check(
            unsafe {
                RegSetValueExW(
                    self.0,
                    PCWSTR(wide.as_ptr()),
                    None,
                    value.kind,
                    Some(&value.bytes),
                )
            },
            "保存开机启动设置",
        )?;
        if self.read(name)?.as_ref() != Some(value) {
            bail!("无法验证已保存的开机启动设置");
        }
        Ok(())
    }

    pub(super) fn remove(&self, name: &str) -> Result<()> {
        let name = to_wide(name);
        let status = unsafe { RegDeleteValueW(self.0, PCWSTR(name.as_ptr())) };
        if status != ERROR_FILE_NOT_FOUND {
            check(status, "删除旧开机启动设置")?;
        }
        Ok(())
    }
}
