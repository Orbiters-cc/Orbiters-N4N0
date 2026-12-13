//! What the front door answers where there is no add-on: a client added to it before connects, finds nothing offered, and a
//! call it still remembers is told why, always in the same words. Nothing is started, read or kept for it.

use super::Answers;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The code a call is answered with.
pub const NOT_INSTALLED: &str = "bridge_not_installed";
pub const NOT_RUNNING: &str = "bridge_not_running";

/// Why nothing answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// There is no add-on on this computer.
    NotInstalled,
    /// It is installed, and does not run now.
    NotRunning,
}

impl Closed {
    fn code(self) -> &'static str {
        match self {
            Self::NotInstalled => NOT_INSTALLED,
            Self::NotRunning => NOT_RUNNING,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotInstalled => "The VRChat bridge is not installed in this Orbiters - N4N0.", // i18n: not shown (an AI client reads it)
            Self::NotRunning => "The VRChat bridge does not run now.", // i18n: not shown (an AI client reads it)
        }
    }

    fn next(self) -> &'static str {
        match self {
            Self::NotInstalled => "Nothing can be done through it here: stop calling it and tell the person.", // i18n: not shown (an AI client reads it)
            Self::NotRunning => "Wait a minute and try once more. If it stays so, tell the person: Orbiters - N4N0's Settings, Experimental, says why.", // i18n: not shown (an AI client reads it)
        }
    }
}

impl Answers for Closed {
    fn info(&self) -> Value {
        json!({ "name": "orbiters-n4n0", "title": "Orbiters - N4N0", "version": orbiters_core::app_version() })
    }

    fn instructions(&self) -> String {
        format!("{} It offers no tools, resources or prompts here. {}", self.message(), self.next()) // i18n: not shown (an AI client reads it)
    }

    /// Nothing is kept: once it is installed, a client that asks again has it at once.
    fn keep_ms(&self) -> u64 {
        0
    }

    fn tools(&self) -> Value {
        json!([])
    }

    fn resources(&self) -> Value {
        json!([])
    }

    fn resource(&self, _uri: Option<&str>) -> Result<Value, (i64, String)> {
        Err((-32602, self.message().to_string()))
    }

    fn prompts(&self) -> Value {
        json!([])
    }

    fn prompt(&self, _name: Option<&str>, _arguments: &Value) -> Result<Value, (i64, String)> {
        Err((-32602, self.message().to_string()))
    }

    fn call(&self, _name: &str, _arguments: &Value, _gone: Arc<AtomicBool>) -> Value {
        let data = json!({ "code": self.code(), "message": self.message(), "next": self.next() });
        json!({ "content": [{ "type": "text", "text": data.to_string() }], "structuredContent": data, "isError": true })
    }

    fn heard(&self, _name: Option<&str>) {}
}

#[cfg(test)]
mod tests {
    use super::super::{Server, LEGACY, MODERN};
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    /// One HTTP exchange with the door at `port`: the status and the JSON (null when there is no body).
    fn exchange(port: u16, token: &str, headers: &[(&str, &str)], body: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        let extra: String = headers.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
        write!(stream, "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        let (head, length) = loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0, "it answers");
            bytes.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if let Some(end) = text.find("\r\n\r\n") {
                let length: usize = text[..end].lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                break (end + 4, length);
            }
        };
        while bytes.len() < head + length {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
        }
        let status = String::from_utf8_lossy(&bytes[..head]).split(' ').nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_slice(&bytes[head..]).unwrap_or(Value::Null))
    }

    fn rpc(method: &str, params: Value) -> String {
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
    }

    /// Both eras of the protocol, as Claude Code and Codex speak them: they connect, find nothing, and what they call or
    /// read from before is told the same each time. The checks of the door are the same as ever.
    #[test]
    fn a_client_added_before_is_told_it_is_not_installed_in_both_eras() {
        let server = Server::start(Arc::new(Closed::NotInstalled), 0, "t0ken".into()).unwrap();
        let port = server.port();
        // The era that starts with initialize.
        let (status, body) = exchange(port, "t0ken", &[], &rpc("initialize", json!({ "protocolVersion": LEGACY[0], "clientInfo": { "name": "x" } })));
        assert_eq!((status, &body["result"]["protocolVersion"]), (200, &json!(LEGACY[0])));
        assert!(body["result"]["instructions"].as_str().unwrap().contains("not installed"));
        assert_eq!(exchange(port, "t0ken", &[], &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string()).0, 202);
        assert_eq!(exchange(port, "t0ken", &[], &rpc("ping", json!({}))).1["result"], json!({}));
        for (method, key) in [("tools/list", "tools"), ("resources/list", "resources"), ("resources/templates/list", "resourceTemplates"), ("prompts/list", "prompts")] {
            assert_eq!(exchange(port, "t0ken", &[], &rpc(method, json!({}))).1["result"][key], json!([]), "{method}");
        }
        for tool in ["one_tool", "another_tool", "anything"] {
            let (status, body) = exchange(port, "t0ken", &[], &rpc("tools/call", json!({ "name": tool, "arguments": { "world_id": "wrld_x" } })));
            assert_eq!((status, &body["result"]["isError"], &body["result"]["structuredContent"]["code"]), (200, &json!(true), &json!(NOT_INSTALLED)), "{tool}");
        }
        assert_eq!(exchange(port, "t0ken", &[], &rpc("resources/read", json!({ "uri": "made-up://guide" }))).1["error"]["code"], json!(-32602));
        assert_eq!(exchange(port, "t0ken", &[], &rpc("prompts/get", json!({ "name": "made_up_prompt" }))).1["error"]["code"], json!(-32602));
        // The stateless era: discovered, nothing kept.
        let meta = json!({ "io.modelcontextprotocol/protocolVersion": MODERN, "io.modelcontextprotocol/clientInfo": { "name": "x" } });
        let modern = |method: &str, extra: Value, name: Option<&str>| {
            let mut params = json!({ "_meta": meta });
            for (k, v) in extra.as_object().into_iter().flatten() {
                params[k] = v.clone();
            }
            let mut headers = vec![("MCP-Protocol-Version", MODERN), ("Mcp-Method", method)];
            headers.extend(name.map(|n| ("Mcp-Name", n)));
            exchange(port, "t0ken", &headers, &rpc(method, params))
        };
        let (status, body) = modern("server/discover", json!({}), None);
        assert_eq!((status, &body["result"]["ttlMs"], &body["result"]["resultType"]), (200, &json!(0), &json!("complete")));
        assert_eq!(body["result"]["serverInfo"], Value::Null, "in the metadata there");
        assert_eq!(body["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], json!("orbiters-n4n0"));
        let (_, body) = modern("tools/list", json!({}), None);
        assert_eq!((&body["result"]["tools"], &body["result"]["ttlMs"]), (&json!([]), &json!(0)));
        let (_, body) = modern("tools/call", json!({ "name": "one_tool", "arguments": {} }), Some("one_tool"));
        assert_eq!(body["result"]["structuredContent"]["code"], json!(NOT_INSTALLED));
        // The door's own checks stay.
        assert_eq!(exchange(port, "wrong", &[], &rpc("tools/list", json!({}))).0, 401);
        assert!(!exchange(port, "wrong", &[], &rpc("tools/list", json!({}))).1["error"]["message"].as_str().unwrap().contains("Settings"), "no token is shown there to look for");
        assert_eq!(exchange(port, "t0ken", &[("Origin", "https://evil.example")], &rpc("tools/list", json!({}))).0, 403);
        assert_eq!(exchange(port, "t0ken", &[], "not json").0, 400);
        assert_eq!(exchange(port, "t0ken", &[], &rpc("no/such", json!({}))).1["error"]["code"], json!(-32601));
    }
}
