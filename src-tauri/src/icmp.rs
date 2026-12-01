use crate::{CommandError, ProbeStatus};
use std::{
    net::{Ipv4Addr, Ipv6Addr},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

type EchoResult = Result<(ProbeStatus, Option<f64>), CommandError>;

pub(crate) fn probe(host: &str, timeout_ms: u32, shutdown: &AtomicBool) -> EchoResult {
    if shutdown.load(Ordering::Acquire) {
        return Err(CommandError::new("closing", "应用正在关闭"));
    }
    if !valid_target(host) {
        return Err(CommandError::new("invalid_input", "无效的 IP 地址或域名"));
    }
    if !(100..=5000).contains(&timeout_ms) {
        return Err(CommandError::new(
            "invalid_input",
            "超时须在 100–5000 ms 内",
        ));
    }

    let mut command = ping_command(host, timeout_ms)?;
    let output = run_command(
        &mut command,
        Duration::from_millis(u64::from(timeout_ms) + 5000),
        shutdown,
    )?;
    if shutdown.load(Ordering::Acquire) {
        return Err(CommandError::new("closing", "应用正在关闭"));
    }
    parse_output(output)
}

fn valid_target(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.contains(':') {
        let address = if let Some((address, scope)) = host.split_once('%') {
            if scope.is_empty()
                || !scope.bytes().all(|byte| byte.is_ascii_digit())
                || !scope.parse::<u32>().is_ok_and(|index| index > 0)
            {
                return false;
            }
            address
        } else {
            host
        };
        return address.parse::<Ipv6Addr>().is_ok();
    }
    if host.contains('.')
        && host
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return host.parse::<Ipv4Addr>().is_ok();
    }
    host.strip_suffix('.')
        .unwrap_or(host)
        .split('.')
        .all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn process_error(error: impl std::fmt::Display) -> CommandError {
    CommandError::new("process", format!("系统 Ping 执行失败：{error}"))
}

fn run_command(
    command: &mut Command,
    deadline: Duration,
    shutdown: &AtomicBool,
) -> Result<Output, CommandError> {
    if shutdown.load(Ordering::Acquire) {
        return Err(CommandError::new("closing", "应用正在关闭"));
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(process_error)?;
    // 单次系统 Ping 的输出远小于管道缓冲区，可在进程退出后读取。
    match wait_for_exit(&mut child, deadline, shutdown) {
        Ok(()) => child.wait_with_output().map_err(process_error),
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(error)
        }
    }
}

#[cfg(windows)]
fn wait_for_exit(
    child: &mut Child,
    deadline: Duration,
    shutdown: &AtomicBool,
) -> Result<(), CommandError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::WaitForSingleObject,
    };

    // 分片等待：应用关闭时能在 100ms 内中止并回收在途 PING.EXE 子进程。
    let start = Instant::now();
    loop {
        if shutdown.load(Ordering::Acquire) {
            return Err(CommandError::new("closing", "应用正在关闭"));
        }
        let Some(remaining) = deadline.checked_sub(start.elapsed()) else {
            return Err(process_error("进程未在限定时间内退出"));
        };
        let slice_ms = remaining.min(Duration::from_millis(100)).as_millis() as u32;
        match unsafe { WaitForSingleObject(child.as_raw_handle(), slice_ms.max(1)) } {
            WAIT_OBJECT_0 => return Ok(()),
            WAIT_TIMEOUT => continue,
            _ => return Err(process_error(std::io::Error::last_os_error())),
        }
    }
}

#[cfg(not(windows))]
fn wait_for_exit(
    child: &mut Child,
    deadline: Duration,
    shutdown: &AtomicBool,
) -> Result<(), CommandError> {
    let start = Instant::now();
    while child.try_wait().map_err(process_error)?.is_none() {
        if shutdown.load(Ordering::Acquire) {
            return Err(CommandError::new("closing", "应用正在关闭"));
        }
        if start.elapsed() >= deadline {
            return Err(process_error("进程未在限定时间内退出"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(windows)]
fn ping_command(host: &str, timeout_ms: u32) -> Result<Command, CommandError> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, os::windows::process::CommandExt};
    use windows_sys::Win32::{
        System::SystemInformation::GetSystemDirectoryW, System::Threading::CREATE_NO_WINDOW,
    };

    let mut directory = [0_u16; 260];
    // 接口最多写入指定长度，返回的长度不含结尾空字符。
    let length = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
    if length == 0 || length as usize >= directory.len() {
        return Err(process_error("无法定位 Windows 系统目录"));
    }
    let path = std::path::PathBuf::from(OsString::from_wide(&directory[..length as usize]));
    let mut command = Command::new(path.join("PING.EXE"));
    command
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-n", "1", "-w", &timeout_ms.to_string(), host]);
    Ok(command)
}

#[cfg(windows)]
fn decode_oem(bytes: &[u8]) -> Result<String, CommandError> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MB_ERR_INVALID_CHARS};

    if bytes.is_ascii() {
        return Ok(String::from_utf8_lossy(bytes).into_owned());
    }
    let input_len = i32::try_from(bytes.len()).map_err(process_error)?;
    // 先向 Windows 查询所需长度，再写入等长且可写的缓冲区。
    let len = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            input_len,
            std::ptr::null_mut(),
            0,
        )
    };
    if len <= 0 {
        return Err(CommandError::new(
            "unknown_output",
            "无法解码系统 Ping 输出",
        ));
    }
    let mut wide = vec![0_u16; len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            input_len,
            wide.as_mut_ptr(),
            len,
        )
    };
    if written != len {
        return Err(CommandError::new(
            "unknown_output",
            "无法解码系统 Ping 输出",
        ));
    }
    String::from_utf16(&wide)
        .map_err(|_| CommandError::new("unknown_output", "系统 Ping 输出编码无效"))
}

#[cfg(windows)]
fn parse_output(output: Output) -> EchoResult {
    let stdout = decode_oem(&output.stdout)?;
    let stderr = decode_oem(&output.stderr)?;
    parse_windows_reply(&stdout, &stderr)
}

#[cfg(any(windows, test))]
fn parse_windows_reply(stdout: &str, stderr: &str) -> EchoResult {
    for line in stdout.lines().chain(stderr.lines()) {
        let line = line.trim().to_ascii_lowercase();
        if line.starts_with("ping request could not find host")
            || line.starts_with("ping 请求找不到主机")
        {
            return Err(CommandError::new("dns", "DNS 解析失败：找不到目标主机"));
        }
        if line.contains("general failure")
            || line.contains("传输失败")
            || line.contains("常见故障")
            || line.contains("无法联系 ip 驱动程序")
            || line.starts_with("ping: transmit failed")
        {
            return Err(process_error(line));
        }
        let payload = if let Some(reply) = line.strip_prefix("reply from ") {
            reply.split_once(": ").map(|(_, payload)| payload)
        } else if let Some(reply) = line.strip_prefix("来自 ") {
            reply
                .split_once(" 的回复:")
                .or_else(|| reply.split_once(" 的回复："))
                .map(|(_, payload)| payload)
        } else {
            None
        };

        match payload
            .unwrap_or(&line)
            .trim()
            .trim_end_matches(['.', '。'])
        {
            "request timed out" | "请求超时" => return Ok((ProbeStatus::Timeout, None)),
            "destination net unreachable"
            | "destination network unreachable"
            | "destination host unreachable"
            | "destination protocol unreachable"
            | "destination port unreachable"
            | "destination unreachable"
            | "无法访问目标网"
            | "无法访问目标网络"
            | "无法访问目标主机"
            | "无法访问目标协议"
            | "无法访问目标端口"
            | "目标不可达"
            | "目标主机不可达" => return Ok((ProbeStatus::Unreachable, None)),
            _ => {}
        }

        if let Some(payload) = payload {
            for token in payload.split_whitespace() {
                if matches!(token, "time<1ms" | "时间<1ms") {
                    return Ok((ProbeStatus::Reply, Some(0.0)));
                }
                let ms = token
                    .strip_prefix("time=")
                    .or_else(|| token.strip_prefix("时间="))
                    .and_then(|time| time.strip_suffix("ms"))
                    .and_then(|ms| ms.parse::<u32>().ok());
                if let Some(ms) = ms {
                    return Ok((ProbeStatus::Reply, Some(f64::from(ms))));
                }
            }
        }
    }
    Err(CommandError::new(
        "unknown_output",
        "无法识别系统 Ping 输出",
    ))
}

#[cfg(not(windows))]
fn ping_command(host: &str, timeout_ms: u32) -> Result<Command, CommandError> {
    let mut command = Command::new("ping");
    command.env("LC_ALL", "C").args([
        "-c",
        "1",
        "-W",
        &timeout_ms.div_ceil(1000).to_string(),
        host,
    ]);
    Ok(command)
}

#[cfg(not(windows))]
fn parse_output(output: Output) -> EchoResult {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stdout.lines() {
        if line.contains(" bytes from ") {
            let ms = line
                .split_once(" time=")
                .and_then(|(_, value)| value.split_whitespace().next())
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|ms| ms.is_finite() && *ms >= 0.0);
            if ms.is_some() {
                return Ok((ProbeStatus::Reply, ms));
            }
        }
        if line.contains("Destination ") && line.contains(" Unreachable") {
            return Ok((ProbeStatus::Unreachable, None));
        }
    }
    if stderr.contains("Name or service not known")
        || stderr.contains("Temporary failure in name resolution")
        || stderr.contains("Unknown host")
    {
        return Err(CommandError::new("dns", "DNS 解析失败：找不到目标主机"));
    }
    if !stderr.trim().is_empty() {
        return Err(process_error(stderr.trim()));
    }
    if output.status.code() == Some(1) && stdout.contains("1 packets transmitted, 0 received") {
        return Ok((ProbeStatus::Timeout, None));
    }
    Err(CommandError::new(
        "unknown_output",
        "无法识别系统 Ping 输出",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chinese_and_english_ipv4_and_ipv6_replies() {
        for (output, expected) in [
            ("来自 127.0.0.1 的回复: 字节=32 时间<1ms TTL=128", 0.0),
            ("来自 ::1 的回复: 时间<1ms ", 0.0),
            ("Reply from 192.0.2.4: bytes=32 time=17ms TTL=64", 17.0),
            ("Reply from 2001:db8::1: time=25ms ", 25.0),
        ] {
            assert_eq!(
                parse_windows_reply(output, "").unwrap(),
                (ProbeStatus::Reply, Some(expected))
            );
        }
    }

    #[test]
    fn distinguishes_network_results_from_execution_errors() {
        assert_eq!(
            parse_windows_reply("请求超时。", "").unwrap(),
            (ProbeStatus::Timeout, None)
        );
        assert_eq!(
            parse_windows_reply("Reply from 192.0.2.4: Destination host unreachable.", "").unwrap(),
            (ProbeStatus::Unreachable, None)
        );
        assert_eq!(
            parse_windows_reply("来自 192.0.2.4 的回复: 无法访问目标主机。", "").unwrap(),
            (ProbeStatus::Unreachable, None)
        );
        assert_eq!(
            parse_windows_reply("Ping 请求找不到主机 test.invalid。", "")
                .unwrap_err()
                .code,
            "dns"
        );
        assert_eq!(
            parse_windows_reply("", "PING: transmit failed. General failure.")
                .unwrap_err()
                .code,
            "process"
        );
        assert_eq!(
            parse_windows_reply("最短 = 0ms，最长 = 0ms，平均 = 0ms", "")
                .unwrap_err()
                .code,
            "unknown_output"
        );
    }

    #[test]
    fn validates_addresses_and_literal_arguments() {
        for host in [
            "127.0.0.1",
            "::1",
            "fe80::1%12",
            "EXAMPLE.net.",
            "localhost",
        ] {
            assert!(valid_target(host), "{host}");
        }
        for host in [
            "-t",
            "/?",
            "a b",
            "example.net:443",
            "example..net",
            "1.1.1.999",
            "::1%foo",
            "::1%0",
        ] {
            assert!(!valid_target(host), "{host}");
        }
    }

    #[test]
    fn aborts_immediately_when_shutdown_is_requested() {
        let shutdown = AtomicBool::new(true);
        let error = probe("127.0.0.1", 1000, &shutdown).unwrap_err();
        assert_eq!(error.code, "closing");
    }
}
