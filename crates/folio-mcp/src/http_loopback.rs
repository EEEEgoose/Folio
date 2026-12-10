use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use folio_db::FolioDb;
use rmcp::model::JsonObject;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::tools::{all_folio_mcp_tools, dispatch_mcp_tool_call};

pub struct LoopbackMcpHandle {
    pub addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
}

impl LoopbackMcpHandle {
    pub fn endpoint_url(&self) -> String {
        format!("http://{}/api/mcp", self.addr)
    }

    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

impl Drop for LoopbackMcpHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 启动桌面端运行期内嵌 HTTP Loopback MCP Server（默认 `127.0.0.1:3080/api/mcp`，严格仅绑定本地回环）
pub async fn start_http_loopback_mcp_server(
    data_dir: Option<PathBuf>,
    bind_addr: &str,
) -> std::io::Result<LoopbackMcpHandle> {
    let listener = TcpListener::bind(bind_addr).await?;
    let addr = listener.local_addr()?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let shut_clone = Arc::clone(&shutdown);

    tokio::spawn(async move {
        loop {
            if shut_clone.load(Ordering::SeqCst) {
                break;
            }
            if let Ok((stream, _)) = listener.accept().await {
                let dir = data_dir.clone();
                tokio::spawn(async move {
                    let _ = handle_loopback_conn(stream, dir).await;
                });
            }
        }
    });

    Ok(LoopbackMcpHandle { addr, shutdown })
}

async fn handle_loopback_conn(
    mut stream: TcpStream,
    data_dir: Option<PathBuf>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(8192);
    let mut tmp = [0u8; 8192];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
    }

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let path = parts.next().unwrap_or("/");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len = headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let body_start = header_end + 4;
    while buf.len() < body_start + content_len {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let take = content_len.min(buf.len().saturating_sub(body_start));
    let body = &buf[body_start..body_start + take];

    if method == "OPTIONS" {
        return write_http_json(&mut stream, 204, &json!({})).await;
    }

    if method == "GET" && (path == "/api/mcp" || path == "/api/mcp/health") {
        let tools_count = all_folio_mcp_tools().len();
        return write_http_json(
            &mut stream,
            200,
            &json!({
                "status": "ok",
                "server": "folio-mcp",
                "transport": "streamable-http-loopback",
                "toolsCount": tools_count,
                "version": env!("CARGO_PKG_VERSION"),
            }),
        )
        .await;
    }

    if method != "POST" || !path.starts_with("/api/mcp") {
        return write_http_json(&mut stream, 404, &json!({ "error": "Not Found" })).await;
    }

    // Bearer Token 校验：若本地已配置活跃 mcp_tokens，则强制验证 Bearer Token；否则允许本机 Loopback 免密直连
    let token_name = match authenticate_loopback_bearer(data_dir.clone(), &headers) {
        Ok(name) => name,
        Err(err_msg) => {
            return write_http_json(&mut stream, 401, &json!({ "error": err_msg })).await;
        }
    };

    let Ok(rpc_req) = serde_json::from_slice::<Value>(body) else {
        return write_http_json(
            &mut stream,
            400,
            &json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": "Parse error" }
            }),
        )
        .await;
    };

    let id = rpc_req.get("id").cloned().unwrap_or(Value::Null);
    let rpc_method = rpc_req
        .get("method")
        .and_then(|m| m.as_str())
        .unwrap_or("");

    // JSON-RPC Notification（无 id 字段）直接返回 202/204
    if rpc_req.get("id").is_none() || rpc_method.starts_with("notifications/") {
        return write_http_empty(&mut stream, 202).await;
    }

    let rpc_resp = match rpc_method {
        "initialize" => {
            let req_proto = rpc_req
                .pointer("/params/protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-03-26");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": req_proto,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "folio-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })
        }

        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),

        "tools/list" => {
            let tools = all_folio_mcp_tools();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": tools
                }
            })
        }

        "tools/call" => {
            let tool_name = rpc_req
                .pointer("/params/name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args: JsonObject = rpc_req
                .pointer("/params/arguments")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();

            match dispatch_mcp_tool_call(data_dir, &token_name, tool_name, args).await {
                Ok(val) => {
                    let pretty =
                        serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": pretty }],
                            "structuredContent": val,
                            "isError": false
                        }
                    })
                }
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    }
                }),
            }
        }

        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {rpc_method}")
            }
        }),
    };

    write_http_json(&mut stream, 200, &rpc_resp).await
}

fn authenticate_loopback_bearer(
    data_dir: Option<PathBuf>,
    headers: &HashMap<String, String>,
) -> Result<String, String> {
    let (db, _) = FolioDb::open_with_paths(data_dir).map_err(|e| e.to_string())?;
    let active_tokens: Vec<_> = db
        .list_mcp_tokens()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.revoked_at.is_none())
        .collect();

    let raw_bearer = headers
        .get("authorization")
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    match (active_tokens.is_empty(), raw_bearer) {
        (_, Some(raw)) => {
            let rec = db
                .verify_mcp_bearer_token(&raw)
                .map_err(|e| e.to_string())?;
            Ok(rec.name)
        }
        (true, None) => Ok("Local Loopback Agent".to_string()),
        (false, None) => Err("本机已启用 MCP 访问令牌保护，请在 Authorization: Bearer <wsk_...> 中携带有效令牌".to_string()),
    }
}

async fn write_http_empty(stream: &mut TcpStream, status: u16) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} Accepted\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await?;
    stream.flush().await
}

async fn write_http_json(
    stream: &mut TcpStream,
    status: u16,
    payload: &Value,
) -> std::io::Result<()> {
    let body = if status == 204 {
        Vec::new()
    } else {
        serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec())
    };
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Authorization, Content-Type, Mcp-Session-Id\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(&body).await?;
    }
    stream.flush().await
}
