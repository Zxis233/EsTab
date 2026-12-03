use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(crate) fn app_data() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(|path| PathBuf::from(path).join("EsTab"))
        .ok_or_else(|| io::Error::other("无法定位本机的应用数据目录"))
}

pub(crate) fn write_toml(path: &Path, data: &impl Serialize) -> io::Result<()> {
    let encoded = toml::to_string_pretty(data).map_err(io::Error::other)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(encoded.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
