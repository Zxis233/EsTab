use std::{
    env,
    io::{self, Read},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Device {
    pub serial: String,
    pub description: String,
    transport_id: Option<u64>,
}

impl Device {
    fn selector(&self) -> [String; 2] {
        match self.transport_id {
            Some(id) => ["-t".into(), id.to_string()],
            None => ["-s".into(), self.serial.clone()],
        }
    }
}

pub(crate) fn devices() -> io::Result<Vec<Device>> {
    let output = run(&["devices", "-l"])?;
    Ok(parse_devices(&output))
}

fn parse_devices(output: &str) -> Vec<Device> {
    output
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let serial = words.next()?;
            if words.next()? != "device" {
                return None;
            }
            let mut transport_id = None;
            let mut model = None;
            let mut device = None;
            for word in words {
                if let Some(value) = word.strip_prefix("transport_id:") {
                    transport_id = value.parse().ok();
                } else if let Some(value) = word.strip_prefix("model:") {
                    model = Some(value.replace('_', " "));
                } else if let Some(value) = word.strip_prefix("device:") {
                    device = Some(value);
                }
            }
            let title = model.as_deref().or(device).unwrap_or("ADB 设备");
            Some(Device {
                serial: serial.to_owned(),
                description: format!("{title} · {serial}"),
                transport_id,
            })
        })
        .collect()
}

pub(crate) struct Forward {
    selector: [String; 2],
    endpoint: String,
}

impl Forward {
    pub(crate) fn open(device: &Device, port: u16) -> io::Result<Option<Self>> {
        let selector = device.selector();
        let endpoint = format!("tcp:{port}");
        let targets = adb_on(&selector, &["reverse", "--list"])?;
        match destination(&targets, &endpoint) {
            Some(existing) if existing == endpoint => return Ok(None),
            Some(existing) => {
                return Err(io::Error::other(format!(
                    "平板端口 {port} 已转发到 {existing}。请为 EsTab 选择其他端口。"
                )));
            }
            None => {}
        }
        adb_on(&selector, &["reverse", "--no-rebind", &endpoint, &endpoint])?;
        Ok(Some(Self { selector, endpoint }))
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        if let Ok(targets) = adb_on(&self.selector, &["reverse", "--list"])
            && destination(&targets, &self.endpoint) == Some(self.endpoint.as_str())
        {
            let _ = adb_on(&self.selector, &["reverse", "--remove", &self.endpoint]);
        }
    }
}

fn destination<'a>(output: &'a str, remote: &str) -> Option<&'a str> {
    output.lines().find_map(|line| {
        let mut parts = line.split_whitespace().rev();
        let local = parts.next()?;
        (parts.next()? == remote).then_some(local)
    })
}

fn adb_on(selector: &[String; 2], operation: &[&str]) -> io::Result<String> {
    let mut arguments = vec![selector[0].as_str(), selector[1].as_str()];
    arguments.extend_from_slice(operation);
    run(&arguments)
}

fn spawn(
    executable: impl AsRef<std::ffi::OsStr>,
    args: &[&str],
) -> io::Result<std::process::Child> {
    Command::new(executable)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn run(args: &[&str]) -> io::Result<String> {
    let mut child = match spawn("adb.exe", args) {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let sdk = env::var_os("ANDROID_HOME")
                .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
                .map(PathBuf::from)
                .or_else(|| {
                    env::var_os("LOCALAPPDATA")
                        .map(|path| PathBuf::from(path).join("Android").join("Sdk"))
                });
            let executable = sdk
                .map(|path| path.join("platform-tools").join("adb.exe"))
                .filter(|path| path.is_file())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        "找不到 ADB，请安装 Android Platform Tools",
                    )
                })?;
            spawn(executable, args)?
        }
        Err(error) => return Err(error),
    };
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let drain = |reader: &mut dyn Read| {
        let mut output = Vec::new();
        reader.read_to_end(&mut output)?;
        Ok::<_, io::Error>(String::from_utf8_lossy(&output).into_owned())
    };
    thread::scope(|scope| {
        let stdout = scope.spawn(move || drain(&mut stdout));
        let stderr = scope.spawn(move || drain(&mut stderr));
        let limit = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= limit {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "ADB 未在五秒内响应",
                ));
            }
            thread::sleep(Duration::from_millis(30));
        };
        let out = stdout.join().unwrap()?;
        let err = stderr.join().unwrap()?;
        if status.success() {
            Ok(out)
        } else {
            let message = if err.trim().is_empty() {
                out.trim()
            } else {
                err.trim()
            };
            Err(io::Error::other(format!(
                "ADB 操作失败（{status}）{message}"
            )))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_selects_authorized_devices_and_keeps_their_transport() {
        let found = parse_devices(
            "List of devices attached\r\n\
            phone unauthorized transport_id:1\r\n\
            pad device product:elish model:Mi_Pad_5_Pro device:elish transport_id:2\r\n\
            spare offline transport_id:3\r\n",
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].selector(), ["-t", "2"]);
    }

    #[test]
    fn reads_only_the_matching_remote_port() {
        let output = "UsbFfs tcp:27183 tcp:27185\nUsbFfs tcp:5000 tcp:27183\n";
        assert_eq!(destination(output, "tcp:27183"), Some("tcp:27185"));
        assert_eq!(destination(output, "tcp:1234"), None);
    }
}
