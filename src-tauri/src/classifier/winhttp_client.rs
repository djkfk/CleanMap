use std::ffi::c_void;
use std::fmt;

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::privilege::to_wide_null;

const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const ERROR_WINHTTP_TIMEOUT_CODE: u32 = 12002;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    InvalidUrl(String),
    Transport(String),
    Timeout,
    HttpStatus { status: u16, body_snippet: String },
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::InvalidUrl(msg) => write!(f, "接口地址格式无效：{msg}"),
            HttpError::Transport(msg) => write!(f, "网络请求失败：{msg}"),
            HttpError::Timeout => write!(f, "大模型接口请求超时，请检查网络或适当调大超时时间"),
            HttpError::HttpStatus { status, body_snippet } => match *status {
                401 | 403 => write!(f, "鉴权失败 (HTTP {status})：请检查 API Key 是否有效或有对应模型权限"),
                404 => write!(f, "接口或模型不存在 (HTTP 404)：请检查 Base URL 与 Model 名称是否正确"),
                429 => write!(f, "请求频率受限或额度不足 (HTTP 429)：请稍后重试或检查账户余额"),
                _ => {
                    if body_snippet.is_empty() {
                        write!(f, "模型服务端返回异常状态 (HTTP {status})")
                    } else {
                        write!(f, "模型服务端返回异常 (HTTP {status})：{body_snippet}")
                    }
                }
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEndpoint {
    pub is_https: bool,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() {
            None
        } else {
            Some(Self(raw))
        }
    }

    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn is_versioned_api_suffix(path_no_trailing: &str) -> bool {
    let Some(last) = path_no_trailing.rsplit('/').next() else {
        return false;
    };
    let lower = last.to_ascii_lowercase();
    lower.starts_with('v')
        && lower.len() >= 2
        && lower[1..].chars().all(|c| c.is_ascii_digit())
}

pub fn normalize_chat_completions_url(base_url: &str) -> Result<String, HttpError> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err(HttpError::InvalidUrl("接口地址不能为空".to_string()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(HttpError::InvalidUrl(
            "仅支持 http:// 或 https:// 协议地址".to_string(),
        ));
    }

    let cleaned = trimmed.trim_end_matches('/');
    let endpoint = parse_endpoint(cleaned)?;
    let path_lower = endpoint.path_and_query.to_ascii_lowercase();
    let path_trimmed = path_lower.trim_end_matches('/');

    if path_trimmed.ends_with("/chat/completions") {
        return Ok(cleaned.to_string());
    }
    if is_versioned_api_suffix(path_trimmed) {
        return Ok(format!("{cleaned}/chat/completions"));
    }
    Ok(format!("{cleaned}/v1/chat/completions"))
}

pub fn parse_endpoint(url: &str) -> Result<ParsedEndpoint, HttpError> {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(HttpError::InvalidUrl(
            "接口地址包含非法换行符、控制字符或空白字符".to_string(),
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let (is_https, rest) = if lower.starts_with("https://") {
        (true, &trimmed[8..])
    } else if lower.starts_with("http://") {
        (false, &trimmed[7..])
    } else {
        return Err(HttpError::InvalidUrl(
            "仅支持 http:// 或 https:// 协议地址".to_string(),
        ));
    };

    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };

    if authority.is_empty() {
        return Err(HttpError::InvalidUrl("缺少主机名".to_string()));
    }

    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = if authority.starts_with('[') {
        // IPv6 literal, e.g. [::1]:11434
        let close = authority
            .find(']')
            .ok_or_else(|| HttpError::InvalidUrl("IPv6 地址缺少闭合括号".to_string()))?;
        let host_part = &authority[1..close];
        let after = &authority[close + 1..];
        let port = if let Some(p_str) = after.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| HttpError::InvalidUrl(format!("无效端口号: {p_str}")))?
        } else if after.is_empty() {
            default_port
        } else {
            return Err(HttpError::InvalidUrl("主机端口格式错误".to_string()));
        };
        (host_part.to_string(), port)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let port = p_str
            .parse::<u16>()
            .map_err(|_| HttpError::InvalidUrl(format!("无效端口号: {p_str}")))?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), default_port)
    };

    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(HttpError::InvalidUrl("主机名不合法".to_string()));
    }

    Ok(ParsedEndpoint {
        is_https,
        host,
        port,
        path_and_query: path_and_query.to_string(),
    })
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn map_winhttp_err(context: &str, err: windows::core::Error) -> HttpError {
    let raw_code = (err.code().0 as u32) & 0xFFFF;
    if raw_code == ERROR_WINHTTP_TIMEOUT_CODE {
        HttpError::Timeout
    } else {
        HttpError::Transport(format!("{context}: {err}"))
    }
}

pub fn post_json(
    url: &str,
    api_key: Option<&str>,
    body_json: &str,
    timeout_secs: u32,
) -> Result<String, HttpError> {
    let endpoint = parse_endpoint(url)?;
    let recv_timeout_ms = (timeout_secs.clamp(5, 120) as i32) * 1000;

    let session = unsafe {
        let access_type = if is_loopback_host(&endpoint.host) {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        };
        let mut raw = WinHttpOpen(
            w!("ClearMap/1.5"),
            access_type,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if raw.is_null() && !is_loopback_host(&endpoint.host) {
            raw = WinHttpOpen(
                w!("ClearMap/1.5"),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
        }
        WinHttpHandle::new(raw)
            .ok_or_else(|| HttpError::Transport("初始化 WinHTTP 会话失败".to_string()))?
    };

    unsafe {
        let _ = WinHttpSetTimeouts(session.raw(), 5_000, 8_000, 10_000, recv_timeout_ms);
    }

    let host_w = to_wide_null(&endpoint.host);
    let connect = unsafe {
        WinHttpHandle::new(WinHttpConnect(
            session.raw(),
            PCWSTR(host_w.as_ptr()),
            endpoint.port,
            0,
        ))
        .ok_or_else(|| HttpError::Transport(format!("无法连接至主机 {}", endpoint.host)))?
    };

    let path_w = to_wide_null(&endpoint.path_and_query);
    let flags = if endpoint.is_https {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let request = unsafe {
        WinHttpHandle::new(WinHttpOpenRequest(
            connect.raw(),
            w!("POST"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))
        .ok_or_else(|| HttpError::Transport("创建 HTTP 请求句柄失败".to_string()))?
    };

    let mut headers = String::from("Content-Type: application/json\r\nAccept: application/json\r\n");
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        if key.chars().any(char::is_control) {
            return Err(HttpError::InvalidUrl(
                "API Key 包含非法控制字符或换行符".to_string(),
            ));
        }
        headers.push_str(&format!("Authorization: Bearer {key}\r\n"));
    }
    let headers_u16: Vec<u16> = headers.encode_utf16().collect();
    let body_bytes = body_json.as_bytes();

    unsafe {
        WinHttpSendRequest(
            request.raw(),
            Some(&headers_u16),
            Some(body_bytes.as_ptr() as *const c_void),
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        )
        .map_err(|e| map_winhttp_err("发送请求失败", e))?;

        WinHttpReceiveResponse(request.raw(), std::ptr::null_mut())
            .map_err(|e| map_winhttp_err("等待服务端响应失败", e))?;
    }

    let mut status_code: u32 = 0;
    let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.raw(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut u32 as *mut c_void),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| map_winhttp_err("读取 HTTP 状态码失败", e))?;
    }

    let mut response_buf: Vec<u8> = Vec::new();
    loop {
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(request.raw(), &mut avail)
                .map_err(|e| map_winhttp_err("查询响应数据长度失败", e))?;
        }
        if avail == 0 {
            break;
        }
        if response_buf.len().saturating_add(avail as usize) > MAX_RESPONSE_BYTES {
            return Err(HttpError::Transport("服务端响应体积超出安全上限 (2 MB)".to_string()));
        }
        let mut chunk = vec![0u8; avail as usize];
        let mut read_bytes: u32 = 0;
        unsafe {
            WinHttpReadData(
                request.raw(),
                chunk.as_mut_ptr() as *mut c_void,
                avail,
                &mut read_bytes,
            )
            .map_err(|e| map_winhttp_err("读取响应数据失败", e))?;
        }
        if read_bytes == 0 {
            break;
        }
        response_buf.extend_from_slice(&chunk[..read_bytes as usize]);
    }

    let body_text = String::from_utf8_lossy(&response_buf).to_string();
    if !(200..300).contains(&status_code) {
        let snippet: String = body_text.trim().chars().take(180).collect();
        return Err(HttpError::HttpStatus {
            status: status_code as u16,
            body_snippet: snippet,
        });
    }

    Ok(body_text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[test]
    fn test_normalize_chat_completions_url_matrix() {
        assert_eq!(
            normalize_chat_completions_url("https://api.deepseek.com").unwrap(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_completions_url("https://api.deepseek.com/v1/").unwrap(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_completions_url("https://dashscope.aliyuncs.com/compatible-mode/v1")
                .unwrap(),
            "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_completions_url("https://open.bigmodel.cn/api/paas/v4").unwrap(),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            normalize_chat_completions_url("https://example.com/custom/chat/completions").unwrap(),
            "https://example.com/custom/chat/completions"
        );
        assert_eq!(
            normalize_chat_completions_url("http://127.0.0.1:11434").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert!(matches!(
            normalize_chat_completions_url("ftp://example.com"),
            Err(HttpError::InvalidUrl(_))
        ));
        assert!(matches!(
            normalize_chat_completions_url("   "),
            Err(HttpError::InvalidUrl(_))
        ));
    }

    #[test]
    fn test_winhttp_post_json_against_local_loopback_server() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(Mutex::new(Vec::<String>::new()));
        let cap_clone = Arc::clone(&captured);

        let handle = std::thread::spawn(move || {
            for idx in 0..3 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                cap_clone.lock().unwrap().push(req);

                let resp = match idx {
                    0 | 1 => {
                        let body = r#"{"ok":true,"msg":"hello-winhttp"}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    }
                    _ => {
                        let body = r#"{"error":"invalid api key"}"#;
                        format!(
                            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    }
                };
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let url = format!("http://127.0.0.1:{port}/v1/chat/completions");

        // 1. 带 API Key 的 200 成功请求
        let ok_body = post_json(&url, Some("test-token"), r#"{"model":"demo"}"#, 10)
            .expect("200 with bearer");
        assert!(ok_body.contains("hello-winhttp"));

        // 2. 不带 API Key (Ollama 模式)
        let ok_no_key = post_json(&url, None, r#"{"model":"qwen"}"#, 10).expect("200 without key");
        assert!(ok_no_key.contains("hello-winhttp"));

        // 3. 401 鉴权失败映射
        let err = post_json(&url, Some("bad-key"), r#"{"model":"demo"}"#, 10).unwrap_err();
        match &err {
            HttpError::HttpStatus { status, .. } => assert_eq!(*status, 401),
            other => panic!("expected HttpStatus 401, got {other:?}"),
        }
        assert!(err.to_string().contains("鉴权失败"));

        handle.join().unwrap();

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].contains("POST /v1/chat/completions"));
        assert!(reqs[0].to_ascii_lowercase().contains("authorization: bearer test-token"));
        assert!(!reqs[1].to_ascii_lowercase().contains("authorization:"));
    }

    #[test]
    fn test_rejects_crlf_and_control_chars_in_url_and_api_key() {
        assert!(matches!(
            parse_endpoint("https://api.example.com/v1\r\nX-Evil: 1"),
            Err(HttpError::InvalidUrl(_))
        ));
        assert!(matches!(
            post_json(
                "http://127.0.0.1:1/v1/chat/completions",
                Some("sk-valid\r\nX-Injected: yes"),
                "{}",
                5
            ),
            Err(HttpError::InvalidUrl(_))
        ));
    }
}
