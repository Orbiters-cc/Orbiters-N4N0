//! One press links the VRChat account played here to the Orbiters member. Only Orbiters credentials
//! go to Orbiters. Presence is intentionally a claim, never a proof of ownership.
use crate::account::Api;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The gate of the app's immediate link (`features/mine`): enabled by default unless an administrator disables it.
pub const FEATURE: &str = "vrchat-app-link";

/// How a link was made, as Orbiters says it.
pub const CLAIMED: &str = "claimed";
pub const SESSION: &str = "session";
/// Linked by Orbiters to the member of the same name: theirs for good once their app sees it play (no question).
pub const NAME_MATCH: &str = "name_match";

/// One linked VRChat account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    pub vrchat_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub image_url: String,
    /// `claimed`, `session`, `friend_request`, `staff` or `group`.
    #[serde(default)]
    pub how: String,
    /// False only for a claim not proven yet: what touches other people waits for its proof.
    #[serde(default)]
    pub proven: bool,
    #[serde(default)]
    pub primary: bool,
}

/// Public display data and a conflict warning. Never identifies the other Orbiters member.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub vrchat_id: String,
    pub display_name: String,
    pub image_url: String,
    pub elsewhere: bool,
}

/// `GET /age-verification/me/accounts` (and every change's answer).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accounts {
    #[serde(default)]
    pub accounts: Vec<Linked>,
    #[serde(default)]
    pub max: usize,
    /// A claimed account is enough on this server for "has N4N0" and "Want to play with you" (batch 1329); else a proven one alone.
    #[serde(default)]
    pub friends_on_claim: bool,
}

impl Accounts {
    pub fn find(&self, vrchat_id: &str) -> Option<&Linked> {
        self.accounts.iter().find(|a| a.vrchat_id.eq_ignore_ascii_case(vrchat_id))
    }
}

/// The longest a read of the list waits for Orbiters.
pub const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Orbiters' reasons the app acts on (the answer's `code`).
pub const LINKED_ELSEWHERE: &str = "LINKED_ELSEWHERE";
pub const TOO_MANY_ACCOUNTS: &str = "TOO_MANY_ACCOUNTS";
pub const TOO_MANY_CLAIMS: &str = "TOO_MANY_CLAIMS";
pub const SERVICE_OFFLINE: &str = "SERVICE_OFFLINE";

/// The reason Orbiters gave for refusing (`code`), if it gave one.
pub fn code_of(e: &anyhow::Error) -> Option<&str> {
    e.downcast_ref::<crate::account::ApiError>().and_then(|a| a.code.as_deref())
}

fn path(id: &str) -> String {
    // VRChat user ids are `usr_` and a UUID: nothing to escape; anything else never reaches Orbiters.
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect()
}

impl Api {
    fn authed_json(&self, request: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> anyhow::Result<Accounts> {
        let accounts: Accounts = Self::json(request?)?;
        Ok(accounts)
    }

    /// The member's linked VRChat accounts. Answered within [`READ_TIMEOUT`], or not at all: what shows "Reading…" waits no
    /// longer than that (b1203).
    pub fn vrchat_links(&self, token: &str) -> anyhow::Result<Accounts> {
        self.authed_json(
            self.agent()
                .get(&self.url("age-verification/me/accounts"))
                .config()
                .timeout_global(Some(READ_TIMEOUT))
                .build()
                .header("Authorization", &format!("Bearer {token}"))
                .call(),
        )
    }

    /// Links `vrchat_id` (the account played here, `display_name` as VRChat's log says it) at once, as the app's claim.
    pub fn vrchat_link_claim(&self, token: &str, vrchat_id: &str, display_name: &str) -> anyhow::Result<Accounts> {
        self.authed_json(
            self.agent()
                .post(&self.url("age-verification/me/accounts/claim"))
                .header("Authorization", &format!("Bearer {token}"))
                .send_json(json!({ "vrchatId": vrchat_id, "displayName": display_name })),
        )
    }

    pub fn vrchat_link_preview(&self, token: &str, vrchat_id: &str) -> anyhow::Result<Preview> {
        let response = self
            .agent()
            .post(&self.url("age-verification/me/accounts/preview"))
            .config()
            .timeout_global(Some(READ_TIMEOUT))
            .build()
            .header("Authorization", &format!("Bearer {token}"))
            .send_json(json!({ "vrchatId": vrchat_id }))?;
        Self::json(response)
    }

    /// "Report a problem with this link": a case for Orbiters staff about `vrchat_id` (held by the member, or once linked
    /// to them, or one they tried to link), with how it was linked and its record.
    pub fn vrchat_link_report(&self, token: &str, vrchat_id: &str) -> anyhow::Result<()> {
        let response = self
            .agent()
            .post(&self.url("age-verification/me/accounts/report"))
            .header("Authorization", &format!("Bearer {token}"))
            .send_json(json!({ "vrchatId": vrchat_id }))?;
        Self::json::<serde_json::Value>(response).map(drop)
    }

    /// Makes `vrchat_id` the member's primary VRChat account.
    pub fn vrchat_link_primary(&self, token: &str, vrchat_id: &str) -> anyhow::Result<()> {
        let response = self
            .agent()
            .put(&self.url(&format!("age-verification/me/accounts/{}/primary", path(vrchat_id))))
            .header("Authorization", &format!("Bearer {token}"))
            .send_empty()?;
        Self::json::<serde_json::Value>(response).map(drop)
    }

    /// Unlinks `vrchat_id` from the member.
    pub fn vrchat_link_remove(&self, token: &str, vrchat_id: &str) -> anyhow::Result<()> {
        let response = self
            .agent()
            .delete(&self.url(&format!("age-verification/me/accounts/{}", path(vrchat_id))))
            .header("Authorization", &format!("Bearer {token}"))
            .call()?;
        Self::json::<serde_json::Value>(response).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    /// One request answered with `status` and `body` by a server on this computer; the request as it came (lower case).
    fn answered(status: u16, body: &'static str, call: impl FnOnce(&Api) + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            // The head, then the body as long as the head says (none when it says nothing).
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            while !request.ends_with("\r\n\r\n") && reader.read_line(&mut request).unwrap() > 0 {}
            let head = request.to_ascii_lowercase();
            let length = head.lines().find_map(|line| line.strip_prefix("content-length:")).map_or(0, |n| n.trim().parse::<u64>().unwrap());
            reader.take(length).read_to_string(&mut request).unwrap();
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                .unwrap();
            request
        });
        call(&api);
        server.join().unwrap()
    }

    /// The JSON body of a request as it came.
    fn body(request: &str) -> serde_json::Value {
        serde_json::from_str(request.split_once("\r\n\r\n").map_or("", |(_, b)| b)).unwrap_or_default()
    }

    const ME: &str = "usr_00000000-0000-4000-8000-0000000000a1";
    const LIST: &str = r#"{"accounts":[{"vrchatId":"usr_00000000-0000-4000-8000-0000000000a1","displayName":"Nova","imageUrl":"","how":"claimed","proven":false,"primary":true}],"max":5,"orbitersAccount":{"vrchatId":"usr_00000000-0000-4000-8000-0000000000b0","displayName":"Orbiters"}}"#;

    #[test]
    fn a_claim_sends_the_account_played_with_the_orbiters_credential_only() {
        let request = answered(200, LIST, |api| {
            let got = api.vrchat_link_claim("orbiters-test", ME, "Nova").unwrap();
            let me = got.find(ME).unwrap();
            assert_eq!((me.how.as_str(), me.proven, me.primary), (CLAIMED, false, true));
        });
        assert!(request.starts_with("POST /age-verification/me/accounts/claim "), "{request}");
        assert!(request.to_ascii_lowercase().contains("authorization: bearer orbiters-test"));
        assert!(!request.to_ascii_lowercase().contains("cookie:"), "no VRChat credential goes to Orbiters");
        assert_eq!(body(&request), json!({ "vrchatId": ME, "displayName": "Nova" }), "{request}");
    }

    #[test]
    fn a_refusal_keeps_orbiters_reason() {
        answered(409, r#"{"error":"This VRChat account is linked to another Orbiters account.","code":"LINKED_ELSEWHERE"}"#, |api| {
            let e = api.vrchat_link_claim("orbiters-test", ME, "Nova").unwrap_err();
            assert_eq!(code_of(&e), Some(LINKED_ELSEWHERE));
        });
        answered(403, r#"{"error":"Access denied"}"#, |api| assert_eq!(code_of(&api.vrchat_link_claim("t", ME, "Nova").unwrap_err()), None));
    }

    #[test]
    fn preview_primary_and_unlink_go_to_their_paths() {
        let request = answered(
            200,
            r#"{"vrchatId":"usr_00000000-0000-4000-8000-0000000000a1","displayName":"Nova","imageUrl":"https://example.test/portrait","elsewhere":true}"#,
            |api| {
                let preview = api.vrchat_link_preview("t", ME).unwrap();
                assert!(preview.elsewhere);
                assert_eq!(preview.display_name, "Nova");
            },
        );
        assert!(request.starts_with("POST /age-verification/me/accounts/preview "));
        assert_eq!(body(&request), json!({ "vrchatId": ME }));
        let request = answered(200, r#"{"status":"verified"}"#, |api| api.vrchat_link_primary("t", ME).unwrap());
        assert!(request.starts_with(&format!("PUT /age-verification/me/accounts/{ME}/primary ")));
        let request = answered(200, r#"{"status":"verified"}"#, |api| api.vrchat_link_remove("t", "usr_x/../../admin").unwrap());
        assert!(request.starts_with("DELETE /age-verification/me/accounts/usr_xadmin "), "an id never walks out of its path: {request}");
        let request = answered(200, r#"{"reported":true,"caseId":4}"#, |api| api.vrchat_link_report("t", ME).unwrap());
        assert!(request.starts_with("POST /age-verification/me/accounts/report "));
        assert_eq!(body(&request), json!({ "vrchatId": ME }), "{request}");
        let request = answered(200, LIST, |api| assert_eq!(api.vrchat_links("t").unwrap().accounts.len(), 1));
        assert!(request.starts_with("GET /age-verification/me/accounts "));
    }
}
