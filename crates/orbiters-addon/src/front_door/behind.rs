//! What answers while the add-on runs: the add-on, over the wire. Once it is gone, [`Closed`].

use super::closed::Closed;
use super::Answers;
use crate::wire::app::Link;
use crate::wire::McpAsk;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// How long a client may keep what was listed, while the add-on runs.
const KEEP_MS: u64 = 300_000;

/// Says which add-on answers now, or why none does.
pub type Who = Box<dyn Fn() -> Result<Arc<Link>, Closed> + Send + Sync>;

pub struct Behind(Who);

impl Behind {
    pub fn new(who: Who) -> Self {
        Self(who)
    }

    /// What it answers; else what is said in its place.
    fn ask<T>(&self, ask: McpAsk, read: impl FnOnce(Value) -> Option<T>, closed: impl FnOnce(Closed) -> T) -> T {
        match (self.0)() {
            Ok(link) => link.mcp(ask, None).filter(|v| !v.is_null()).and_then(read).unwrap_or_else(|| closed(Closed::NotRunning)),
            Err(why) => closed(why),
        }
    }
}

impl Answers for Behind {
    fn info(&self) -> Value {
        self.ask(McpAsk::Info, Some, |c| c.info())
    }

    fn instructions(&self) -> String {
        self.ask(McpAsk::Instructions, |v| Some(v.as_str()?.to_string()), |c| c.instructions())
    }

    fn token_is(&self) -> &'static str {
        // Only where Settings has one to show.
        match (self.0)() {
            Ok(_) => "Orbiters - N4N0's Settings, Experimental, has the right one.", // i18n: not shown (the MCP client reads this HTTP answer)
            Err(closed) => closed.token_is(),
        }
    }

    fn keep_ms(&self) -> u64 {
        (self.0)().map_or_else(|closed| closed.keep_ms(), |_| KEEP_MS)
    }

    fn tools(&self) -> Value {
        self.ask(McpAsk::Tools, Some, |c| c.tools())
    }

    fn resources(&self) -> Value {
        self.ask(McpAsk::Resources, Some, |c| c.resources())
    }

    fn resource(&self, uri: Option<&str>) -> Result<Value, (i64, String)> {
        self.ask(McpAsk::Resource { uri: uri.map(str::to_string) }, |v| serde_json::from_value(v).ok(), |c| c.resource(uri))
    }

    fn prompts(&self) -> Value {
        self.ask(McpAsk::Prompts, Some, |c| c.prompts())
    }

    fn prompt(&self, name: Option<&str>, arguments: &Value) -> Result<Value, (i64, String)> {
        self.ask(McpAsk::Prompt { name: name.map(str::to_string), arguments: arguments.clone() }, |v| serde_json::from_value(v).ok(), |c| c.prompt(name, arguments))
    }

    fn call(&self, name: &str, arguments: &Value, gone: Arc<AtomicBool>) -> Value {
        let link = match (self.0)() {
            Ok(link) => link,
            Err(closed) => return closed.call(name, arguments, gone),
        };
        let answer = link.mcp(McpAsk::Call { name: name.into(), arguments: arguments.clone() }, Some(&gone)).filter(|v| !v.is_null());
        answer.unwrap_or_else(|| {
            let data = json!({ "code": "bridge_ended", "message": "The VRChat bridge ended during this call: what it was doing is let go.", "next": "Wait 30 s, then look where things stand before doing anything else." }); // i18n: not shown (an AI client reads it in the tool's answer)
            json!({ "content": [{ "type": "text", "text": data.to_string() }], "structuredContent": data, "isError": true })
        })
    }

    fn heard(&self, name: Option<&str>) {
        if let Ok(link) = (self.0)() {
            link.mcp(McpAsk::Heard { name: name.map(str::to_string) }, None);
        }
    }
}

/// The add-on's end: what `answers` says to `ask`.
pub fn answer(answers: &dyn Answers, ask: McpAsk, gone: Arc<AtomicBool>) -> Value {
    match ask {
        McpAsk::Info => answers.info(),
        McpAsk::Instructions => json!(answers.instructions()),
        McpAsk::Tools => answers.tools(),
        McpAsk::Resources => answers.resources(),
        McpAsk::Resource { uri } => json!(answers.resource(uri.as_deref())),
        McpAsk::Prompts => answers.prompts(),
        McpAsk::Prompt { name, arguments } => json!(answers.prompt(name.as_deref(), &arguments)),
        McpAsk::Call { name, arguments } => answers.call(&name, &arguments, gone),
        McpAsk::Heard { name } => {
            answers.heard(name.as_deref());
            json!(true)
        }
    }
}
