//! What a diagnostics report goes through before it is queued for sending ([`Masker::mask`]): the rules of the Unity tools'
//! `IssueRedactor` (Orbiters Toolkit, `Editor/Reporting`), masking before cutting (a secret cut in half no longer matches), and
//! stricter where this app needs it: it holds VRChat cookies, friends' names, worlds and messages.
//!
//! **Secrets**: Orbiters' tokens (anyone's), sign-in headers, cookies and VRChat's `authcookie_`, passwords and keys in addresses,
//! settings, JSON and command lines, Discord webhooks, JSON web tokens, Git hosts' and API keys, private and store license keys.
//! **Who and where**: e-mails (`%40` too), VRChat ids (`usr_`, `wrld_`, `avtr_`, `grp_`, `inst_`…, old ones without a UUID too) and
//! an instance's owner and nonce, the OS user's and computer's names, the people's names this app knows now ([`Identity::names`]:
//! the signed-in member, the VRChat accounts, friends), names in curly quotes and after "published by", JSON fields that hold a
//! name, a world, a location or a message, every straight-quoted text that is a value, the folders of absolute paths (a file name
//! stays), and web addresses other than Orbiters' own (Orbiters' and VRChat's other pages keep their host alone).
//!
//! Rust's `regex` has no look-around: where the Unity rules look behind or ahead, the match is checked here ([`rewrite`]) and a
//! refused one is tried again a character further on, as a failed look-behind would be.

use regex::{Captures, Regex};
use std::sync::OnceLock;

pub const MASKED: &str = "[masked]";
pub const HIDDEN_PATH: &str = "[path]";
pub const HIDDEN_EMAIL: &str = "[email]";
pub const HIDDEN_REMOTE: &str = "[remote]";
pub const HIDDEN_NAME: &str = "[name]";
pub const HIDDEN_URL: &str = "[url]";
pub const HIDDEN_IP: &str = "[ip]";
pub const USER_FOLDER: &str = "%USERPROFILE%";
pub const USER_NAME: &str = "%USERNAME%";
pub const COMPUTER_NAME: &str = "%COMPUTERNAME%";

/// Names that only ever hold a secret: whatever follows them is masked, spaces included.
const SECRET_NAMES: &str = r"access[_\-]?token|refresh[_\-]?token|id[_\-]?token|auth[_\-]?token|api[_\-]?key|apikey|client[_\-]?secret|secret|private[_\-]?key|password|passwd|passphrase|pwd|two[_\-]?factor[_\-]?auth|authcookie|session[_\-]?id|license[_\-]?key|webhook(?:[_\-]?url)?";
/// Names ordinary text uses too ("Unexpected token"): masked after `=`, and after `:` only when what follows looks like a key.
const WORD_NAMES: &str = "token|auth";
const SECRET_FLAGS: &str = r"access[_\-]?token|refresh[_\-]?token|auth[_\-]?token|token|password|passwd|api[_\-]?key|client[_\-]?secret|secret";
const IDENTITY_FLAGS: &str = "hubSessionId|cloudOrganization|cloudEnvironment|licensingIpc|hubIPC|username|userId";
const PLAIN_JSON: &str = r#"(?:[^"\\]|\\.)*"#;
const ESCAPED_JSON: &str = r#"(?:\\\\\\"|\\\\\\\\|\\[^"\\]|[^"\\])*"#;
/// JSON fields that hold who or where: the Unity tools' list, and what VRChat's answers and this app's own JSON name so (a
/// world's or an avatar's name, a location, a status, a message).
const IDENTITY_NAMES: &str = "author(?:Name|Email)?|committer(?:Name|Email)?|user(?:Name)?|displayName|email|owner(?:Name)?|creator(?:Name)?|machineName|computerName|hostName|avatarName|\
name|worldName|world|friendName|friend|location|instance|instanceId|bio|status|statusDescription|message|text|senderUsername|senderDisplayName|title|description";

/// Common words a user or computer name may be: never masked as a name.
const COMMON_NAMES: &[&str] =
    &["user", "users", "admin", "administrator", "owner", "guest", "default", "unity", "home", "test", "dev", "root", "public", "desktop"];

struct Rx {
    orbiters_token: Regex,
    discord_webhook: Regex,
    url_credentials: Regex,
    authorization: Regex,
    bearer: Regex,
    scheme_token: Regex,
    known_tokens: Regex,
    jwt: Regex,
    query_secret: Regex,
    json_secret: Regex,
    escaped_json_secret: Regex,
    key_value_secret: Regex,
    word_assignment: Regex,
    word_key: Regex,
    command_line_secret: Regex,
    secret_flag_value: Regex,
    identity_flag_value: Regex,
    private_key: Regex,
    cookie_header: Regex,
    auth_cookie: Regex,
    license_key: Regex,
    short_user_folder: Regex,
    git_trailers: Regex,
    remote_scp: Regex,
    email: Regex,
    vrchat_id: Regex,
    instance_tag: Regex,
    machine_ids: Regex,
    hub_arguments: Regex,
    serial: Regex,
    unity_serial: Regex,
    json_identity: Regex,
    escaped_json_identity: Regex,
    windows_path: Regex,
    unix_path: Regex,
    assets_path: Regex,
    user_root_folder: Regex,
    web_address: Regex,
    json_value: Regex,
    escaped_json_value: Regex,
    ipv4: Regex,
    ipv6: Regex,
    quoted_name: Regex,
    published_by: Regex,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a masking rule") // i18n: not shown (a mistake in the source, caught by the tests)
}

fn rx() -> &'static Rx {
    static RX: OnceLock<Rx> = OnceLock::new();
    RX.get_or_init(|| Rx {
        orbiters_token: re(r"(?i)\borbit-[0-9a-f]{8}[0-9a-f\-]*"),
        discord_webhook: re(r"(?i)(discord(?:app)?\.com(?:\\?/)+api(?:\\?/)+(?:v\d+(?:\\?/)+)?webhooks(?:\\?/)+)\d+(?:\\?/)+[\w\-]+"),
        url_credentials: re(r#"(?i)(\b[a-z][a-z0-9+.\-]*:(?:\\?/){2})([^\s/@\\"'<>]+)@([^\s@/\\"'<>])"#),
        authorization: re(r#"(?i)(\b(?:Proxy-)?Authorization\\?["']?\s*[:=]\s*\\?["']?\s*(?:(?:Bearer|Basic|Token|Digest|Bot|Negotiate|NTLM)\s+)?)([^\s"'\\,;]+)"#),
        bearer: re(r"(?i)(\bBearer\s+)[A-Za-z0-9\-._~+/]{8,}=*"),
        scheme_token: re(r"(?i)(\b(?:token|Basic)\s+)[A-Za-z0-9\-._~+/]{16,}=*"),
        known_tokens: re(r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}|glpat-[A-Za-z0-9_\-]{20,}|xox[abprs]-[A-Za-z0-9\-]{10,}|sk-(?:proj-|ant-)?[A-Za-z0-9_\-]{32,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_\-]{35}|npm_[A-Za-z0-9]{36})\b"),
        jwt: re(r"\beyJ[A-Za-z0-9_\-]{6,}\.[A-Za-z0-9_\-]{6,}\.[A-Za-z0-9_\-]*"),
        query_secret: re(r#"(?i)([?&](?:access_token|refresh_token|id_token|token|auth|auth_token|authtoken|key|api_key|apikey|api-key|client_secret|secret|password|passwd|pwd|signature|sig|code|session|sessionid|session_id|t|x-amz-signature|x-amz-credential|x-amz-security-token|x-goog-signature|x-goog-credential)=)[^&\s"'#<>\\]+"#),
        json_secret: re(&format!(r#"(?i)("[\w.\-]{{0,40}}?(?:{SECRET_NAMES}|{WORD_NAMES}|cookie|authorization)"\s*:\s*"){PLAIN_JSON}"#)),
        escaped_json_secret: re(&format!(r#"(?i)(\\"[\w.\-]{{0,40}}?(?:{SECRET_NAMES}|{WORD_NAMES}|cookie|authorization)\\"\s*:\s*\\"){ESCAPED_JSON}"#)),
        key_value_secret: re(&format!(r#"(?i)((?:{SECRET_NAMES})[ \t]*[:=][ \t]*)("[^"\r\n]*"?|'[^'\r\n]*'?|[^"'\s][^\r\n]*)"#)),
        word_assignment: re(&format!(r#"(?i)((?:{WORD_NAMES})[ \t]*=[ \t]*["']?)([^\s"',;&<>\\]{{3,}})"#)),
        word_key: re(&format!(r#"(?i)((?:{WORD_NAMES})[ \t]*:[ \t]*["']?)[A-Za-z0-9\-._~+/]{{16,}}=*"#)),
        command_line_secret: re(&format!(r"(?i)(--?(?:{SECRET_FLAGS})\s+)(\S+)")),
        secret_flag_value: re(&format!(r"(?im)(^[ \t]*--?(?:{SECRET_FLAGS})[ \t]*\r?\n[ \t]*)([^\r\n]+)")),
        identity_flag_value: re(&format!(r"(?im)(^[ \t]*-(?:{IDENTITY_FLAGS})[ \t]*\r?\n[ \t]*)([^\r\n]+)")),
        private_key: re(r"(?is)(-----BEGIN [A-Z ]*PRIVATE KEY-----)(?:.*?(-----END [A-Z ]*PRIVATE KEY-----)|\r?\n.*$)"),
        cookie_header: re(r#"(?i)(\b(?:Set-)?Cookie:[ \t]*)([^\r\n"]+)"#),
        auth_cookie: re(r"(?i)\bauthcookie_[0-9a-z\-]{8,}"),
        license_key: re(r"[0-9A-Fa-f]{8}-[0-9A-Fa-f]{8}-[0-9A-Fa-f]{8}-[0-9A-Fa-f]{8}"),
        short_user_folder: re(r#"(?i)\b[A-Za-z](?::|%3A)(?:[\\/]{1,4}|%5C|%2F)(?:Users|Documents and Settings|Documents%20and%20Settings)(?:[\\/]{1,4}|%5C|%2F)[^\\/\s"'<>|:*?%]{1,6}~\d{1,3}"#),
        git_trailers: re(r"(?i)(\b(?:Author|Committer|Co-authored-by|Signed-off-by|Reviewed-by|Acked-by|Tested-by|Reported-by|Helped-by):[ \t]*)([^\r\n]+)"),
        remote_scp: re(r"(?i)[\w.\-]+@[\w\-]+(?:\.[\w\-]+)+:([\w.~\-]+(?:/[\w.~\-]+)*)"),
        email: re(r"(?i)[A-Za-z0-9._%+\-]+?(?:@|%40)[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}"),
        // VRChat's ids: with a UUID, and the older ones (`usr_` and ten letters and digits); an id has a digit, a word does not.
        vrchat_id: re(r"(?i)(avtr|wrld|usr|file|grp|prop|inst|not|fvrt|gpos|gmem|grol|mod|cal|unk|frq|prnt|inv)_([0-9A-Za-z\-]{6,})"),
        // An instance's owner, its group and its nonce (`~private(usr_…)~nonce(…)`).
        instance_tag: re(r"(?i)(~(?:private|friends|hidden|group|nonce|canRequestInvite|groupAccessType)\()([^)\r\n]*)(\))"),
        machine_ids: re(r#"(?i)(\b(?:Machine|Session|Correlation|External correlation|Device|Hardware|Install(?:ation)?|Hub session|Organi[sz]ation|Org|User|Account|Entitlement group|Client)[ _\-]?Id\\?["']?\s*[:=]\s*\\?["']?)([^\s"',;]+)"#),
        hub_arguments: re(&format!(r"(?i)(-(?:{IDENTITY_FLAGS})\s+)(\S+)")),
        serial: re(r#"(?i)(\bSerial(?:[ _\-]?(?:number|no|key))?(?: assigned to)?\\?["']?\s*[:=]\s*\\?["']?)([^\s"',;]+)"#),
        unity_serial: re(r"[A-Z0-9]{2}-[A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4}-(?:[A-Z0-9]{4}|XXXX)"),
        json_identity: re(&format!(r#"(?i)("(?:{IDENTITY_NAMES})"\s*:\s*"){PLAIN_JSON}"#)),
        escaped_json_identity: re(&format!(r#"(?i)(\\"(?:{IDENTITY_NAMES})\\"\s*:\s*\\"){ESCAPED_JSON}"#)),
        windows_path: re(r#"(?i)([A-Za-z]:[\\/]{1,4}|\\\\[\w.$\-]+\\{1,2}|%USERPROFILE%[\\/]{1,4})((?:[^\\/\r\n"<>|*?:]{1,255}?[\\/]{1,4})*)([^\\/\r\n"'<>|*?:]*)"#),
        unix_path: re(r#"(?i)(/(?:Users|home|Volumes|mnt|media|run/media|private/var/folders|var/folders)/)((?:[^/\r\n"<>|*?:]{1,255}?/)*)([^/\r\n"'<>|*?:]*)"#),
        assets_path: re(r#"(Assets[\\/])((?:[^\\/\r\n"<>|*?:]{1,255}?[\\/])*)([^\\/\r\n"'<>|*?:]*)"#),
        user_root_folder: re(r"(?i)^(?:Users|Documents and Settings|home)[\\/]{1,4}$"),
        web_address: re(r#"(?i)\b(?:https?|wss?|ftp)://(?:[^\s<>"'()\[\]{}\\]|\[masked\])+"#),
        quoted_name: re("\u{201C}[^\u{201D}\r\n]{1,160}\u{201D}"),
        published_by: re(r"(?i)\b(?:published|uploaded|owned) by\s+"),
        // A JSON field and its value, whatever its name: a string, or a number (a code).
        json_value: re(r#""((?:[^"\\\r\n]|\\.){0,200})"(\s*:\s*)("(?:[^"\\\r\n]|\\.)*"|-?\d[\d.eE+-]*)"#),
        escaped_json_value: re(r#"\\"((?:[^"\\\r\n]|\\[^"]){0,200})\\"(\s*:\s*)(\\"(?:[^"\\\r\n]|\\[^"])*\\"|-?\d[\d.eE+-]*)"#),
        ipv4: re(r"\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b(?::\d{1,5})?"),
        ipv6: re(r"(?i)[0-9a-f]{0,4}(?::[0-9a-f]{0,4}){2,7}(?:%[0-9a-z]+)?"),
    })
}

/// Who and where reports are made: the values masked by what they are.
#[derive(Clone, Debug, Default)]
pub struct Identity {
    /// The OS user's own folder (`C:\Users\Jane Doe`).
    pub user_folder: Option<String>,
    pub user_name: Option<String>,
    pub computer_name: Option<String>,
    /// The Orbiters API's host, whose addresses keep their path (the others keep their host at most).
    pub api_host: Option<String>,
    /// Exact values to mask (the signed-in credential).
    pub secrets: Vec<String>,
    /// People's names to mask: the signed-in member's, the VRChat accounts', friends'.
    pub names: Vec<String>,
}

/// The masking of one computer's reports ([`Masker::mask`]).
pub struct Masker {
    secrets: Vec<String>,
    user_folders: Vec<String>,
    computer: Option<Regex>,
    user: Option<Regex>,
    names: Option<Regex>,
    api_host: String,
}

impl Masker {
    pub fn new(identity: &Identity) -> Self {
        let mut user_folders = Vec::new();
        add_spellings(&mut user_folders, identity.user_folder.as_deref());
        let computer =
            identity.computer_name.as_deref().map(str::trim).filter(|c| c.chars().count() >= 3 && !is_common(c)).and_then(|c| word_of(vec![regex::escape(c)]));
        let user = identity.user_name.as_deref().and_then(|n| word_of(name_spellings(n)));
        let names = word_of(identity.names.iter().flat_map(|n| name_spellings(n)).collect());
        let mut secrets: Vec<String> = identity.secrets.iter().filter(|s| s.len() >= 8).cloned().collect();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        Self { secrets, user_folders, computer, user, names, api_host: identity.api_host.clone().unwrap_or_default().to_ascii_lowercase() }
    }

    /// `text` masked, then cut to `limit` characters.
    pub fn redact(&self, text: &str, limit: usize) -> String {
        if text.is_empty() {
            return String::new();
        }
        cut(&self.mask(text), limit)
    }

    /// Every rule, in the Unity tools' order: secrets first, then who and where.
    pub fn mask(&self, text: &str) -> String {
        let rx = rx();
        let mut t = text.to_string();
        for secret in &self.secrets {
            if t.contains(secret.as_str()) {
                t = t.replace(secret.as_str(), MASKED);
            }
        }
        let at = t.contains('@');
        let address = t.contains("://") || t.contains(r":\/\/");
        let assigns = t.contains('=');
        let colon = t.contains(':');
        let quote = t.contains('"');
        let dash = t.contains('-');
        let lines = t.contains('\n');
        if dash && lines && has(&t, "PRIVATE KEY-----") {
            t = sub(&t, &rx.private_key, |_, c| Some(format!("{}\n{MASKED}{}", &c[1], c.get(2).map_or(String::new(), |e| format!("\n{}", e.as_str())))));
        }
        if dash && lines {
            t = sub(&t, &rx.secret_flag_value, |_, c| (!c[2].starts_with('-') && !c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if has(&t, "orbit-") {
            t = rx.orbiters_token.replace_all(&t, MASKED).into_owned();
        }
        if has(&t, "webhooks") {
            t = rx.discord_webhook.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
        }
        if at && address {
            t = sub(&t, &rx.url_credentials, |_, c| (!c[2].eq_ignore_ascii_case("git")).then(|| format!("{}{MASKED}@{}", &c[1], &c[3])));
        }
        if has(&t, "uthorization") {
            t = sub(&t, &rx.authorization, |_, c| (!c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if has(&t, "bearer") {
            t = rx.bearer.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
        }
        if has(&t, "token ") || has(&t, "basic ") {
            t = rx.scheme_token.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
        }
        t = rx.known_tokens.replace_all(&t, MASKED).into_owned();
        if t.contains("eyJ") {
            t = rx.jwt.replace_all(&t, MASKED).into_owned();
        }
        if assigns && (t.contains('?') || t.contains('&')) {
            t = rx.query_secret.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
        }
        if quote && colon {
            t = sub(&t, &rx.json_secret, |text, c| (before(text, c.get(0).map_or(0, |m| m.start())) != Some('\\')).then(|| format!("{}{MASKED}", &c[1])));
            if t.contains("\\\"") {
                t = rx.escaped_json_secret.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
            }
        }
        if colon || assigns {
            t = sub(&t, &rx.key_value_secret, |_, c| {
                let value = &c[2];
                match value.chars().next() {
                    Some(q @ ('"' | '\'')) => Some(format!("{}{q}{MASKED}{q}", &c[1])),
                    _ if value.starts_with(MASKED) => None,
                    _ => Some(format!("{}{MASKED}", &c[1])),
                }
            });
        }
        if assigns {
            t = sub(&t, &rx.word_assignment, |_, c| (!c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if colon {
            t = rx.word_key.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
        }
        if dash {
            t = sub(&t, &rx.command_line_secret, |text, c| {
                let start = c.get(0).map_or(0, |m| m.start());
                let free = before(text, start).is_none_or(|b| !(b.is_alphanumeric() || b == '_' || b == '-'));
                (free && !c[2].starts_with('-')).then(|| format!("{}{MASKED}", &c[1]))
            });
        }
        if has(&t, "cookie:") {
            t = sub(&t, &rx.cookie_header, |_, c| (!c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if has(&t, "authcookie_") {
            t = rx.auth_cookie.replace_all(&t, format!("authcookie_{MASKED}").as_str()).into_owned();
        }
        if dash {
            let hex = |c: char| c.is_ascii_hexdigit() || c == '-';
            t = sub(&t, &rx.license_key, |text, c| {
                let m = c.get(0)?;
                (before(text, m.start()).is_none_or(|b| !hex(b)) && after(text, m.end()).is_none_or(|a| !hex(a))).then(|| MASKED.to_string())
            });
        }
        t = replace_folders(&t, &self.user_folders, USER_FOLDER);
        if t.contains('~') {
            t = sub(&t, &rx.short_user_folder, |text, c| {
                let end = c.get(0)?.end();
                after(text, end)
                    .is_none_or(|a| matches!(a, '\\' | '/' | '"' | '\'' | ':' | ';' | ',' | ')' | '%') || a.is_whitespace())
                    .then(|| USER_FOLDER.to_string())
            });
        }
        self.anonymize(&t)
    }

    fn anonymize(&self, text: &str) -> String {
        let rx = rx();
        let mut t = text.to_string();
        if t.contains("://") {
            t = sub(&t, &rx.web_address, |_, c| Some(self.keep_address(&c[0])));
        }
        let at = t.contains('@');
        let encoded_at = t.contains("%40");
        if t.contains('-') && t.contains('\n') {
            t = sub(&t, &rx.identity_flag_value, |_, c| (!c[2].starts_with('-') && !c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if t.contains(':') {
            t = sub(&t, &rx.git_trailers, |_, c| (!c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if at {
            t = sub(&t, &rx.remote_scp, |text, c| {
                let start = c.get(0)?.start();
                let free = before(text, start).is_none_or(|b| !(b.is_alphanumeric() || matches!(b, '_' | '.' | '-')));
                (free && !c[1].starts_with(|d: char| d.is_ascii_digit())).then(|| HIDDEN_REMOTE.to_string())
            });
        }
        if at || encoded_at {
            t = sub(&t, &rx.email, |text, c| {
                let m = c.get(0)?;
                let free = before(text, m.start()).is_none_or(|b| !(b.is_alphanumeric() || matches!(b, '_' | '.' | '%' | '+' | '-')));
                let ends = after(text, m.end()).is_none_or(|a| !(a.is_alphanumeric() || a == '_' || a == '-'));
                (free && ends).then(|| HIDDEN_EMAIL.to_string())
            });
        }
        // Names before the ids and flags that may hold them.
        for (word, with) in [(&self.computer, COMPUTER_NAME), (&self.user, USER_NAME), (&self.names, HIDDEN_NAME)] {
            if let Some(word) = word {
                t = sub(&t, word, |text, c| {
                    let m = c.get(0)?;
                    let alnum = |c: char| c.is_alphanumeric();
                    (before(text, m.start()).is_none_or(|b| !alnum(b)) && after(text, m.end()).is_none_or(|a| !alnum(a))).then(|| with.to_string())
                });
            }
        }
        if t.contains('\u{201C}') {
            t = rx.quoted_name.replace_all(&t, format!("\u{201C}{HIDDEN_NAME}\u{201D}").as_str()).into_owned();
        }
        if has(&t, " by ") {
            t = published_by(&t);
        }
        if t.contains('_') {
            t = sub(&t, &rx.vrchat_id, |text, c| {
                let start = c.get(0)?.start();
                let free = before(text, start).is_none_or(|b| !b.is_ascii_alphanumeric());
                (free && c[2].bytes().any(|b| b.is_ascii_digit())).then(|| format!("{}_{MASKED}", &c[1]))
            });
        }
        if t.contains('~') {
            t = sub(&t, &rx.instance_tag, |_, c| (&c[2] != MASKED && !c[2].is_empty()).then(|| format!("{}{MASKED}{}", &c[1], &c[3])));
        }
        if has(&t, "id") {
            t = sub(&t, &rx.machine_ids, |_, c| (!c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if t.contains('-') {
            t = sub(&t, &rx.hub_arguments, |text, c| {
                let start = c.get(0)?.start();
                let free = before(text, start).is_none_or(|b| !(b.is_alphanumeric() || b == '_' || b == '-'));
                (free && !c[2].starts_with('-')).then(|| format!("{}{MASKED}", &c[1]))
            });
        }
        if has(&t, "serial") {
            t = sub(&t, &rx.serial, |_, c| (!c[2].starts_with(MASKED)).then(|| format!("{}{MASKED}", &c[1])));
        }
        if t.contains('-') {
            let part = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-';
            t = sub(&t, &rx.unity_serial, |text, c| {
                let m = c.get(0)?;
                (before(text, m.start()).is_none_or(|b| !part(b)) && after(text, m.end()).is_none_or(|a| !part(a))).then(|| MASKED.to_string())
            });
        }
        if t.contains('"') {
            t = sub(&t, &rx.json_identity, |text, c| (before(text, c.get(0).map_or(0, |m| m.start())) != Some('\\')).then(|| format!("{}{MASKED}", &c[1])));
            if t.contains("\\\"") {
                t = rx.escaped_json_identity.replace_all(&t, format!("${{1}}{MASKED}").as_str()).into_owned();
            }
            // Stricter than the Unity tools: the value of any JSON field (a code, a name, a world, a message), whatever the
            // field's name, then any other quoted text, read one quoted text after the other. A file's own name stays.
            t = sub(&t, &rx.json_value, |_, c| Some(format!("\"{}\"{}{}", &c[1], &c[2], masked_value(&c[1], &c[3], "\""))));
            if t.contains("\\\"") {
                t = sub(&t, &rx.escaped_json_value, |_, c| Some(format!("\\\"{}\\\"{}{}", &c[1], &c[2], masked_value(&c[1], &c[3], "\\\""))));
            }
            t = mask_quoted(&t);
        }
        if t.contains('.') {
            t = sub(&t, &rx.ipv4, |text, c| {
                let m = c.get(0)?;
                let octets: Vec<u16> = (1..=4).filter_map(|i| c[i].parse().ok()).collect();
                let part = |ch: char| ch.is_ascii_alphanumeric() || ch == '.';
                let alone = before(text, m.start()).is_none_or(|b| !part(b)) && !text[m.end()..].starts_with(|ch: char| ch == '.' || ch.is_ascii_digit());
                let own = octets.first() == Some(&127) || octets.iter().all(|o| *o == 0);
                (octets.len() == 4 && octets.iter().all(|o| *o <= 255) && alone && !own).then(|| HIDDEN_IP.to_string())
            });
        }
        if t.contains(':') {
            t = sub(&t, &rx.ipv6, |text, c| {
                let m = c.get(0)?;
                let found = m.as_str();
                let word = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | ':' | '.');
                let alone = before(text, m.start()).is_none_or(|b| !word(b)) && after(text, m.end()).is_none_or(|a| !word(a));
                let hex = found.split('%').next().unwrap_or_default().bytes().filter(u8::is_ascii_hexdigit).count();
                let colons = found.bytes().filter(|b| *b == b':').count();
                let address = (found.contains("::") && hex >= 2) || colons >= 5;
                let own = matches!(found, "::1" | "::");
                (alone && address && !own).then(|| HIDDEN_IP.to_string())
            });
        }
        if t.contains(":\\") || t.contains(":/") || t.contains("\\\\") || t.contains(USER_FOLDER) {
            t = hide_windows_paths(&t);
        }
        if t.contains('/') {
            t = hide_unix_paths(&t);
        }
        if t.contains("Assets") {
            t = hide_asset_folders(&t);
        }
        t
    }

    /// Orbiters' API keeps its address without the query (the route tells what failed), its other hosts and VRChat's their
    /// host; any other address goes.
    fn keep_address(&self, url: &str) -> String {
        let value = url.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let rest = &url[value.len()..];
        let Some((scheme, after)) = value.split_once("://") else { return format!("{HIDDEN_URL}{rest}") };
        let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let authority = after[..authority_end].rsplit('@').next().unwrap_or_default().to_ascii_lowercase();
        let host = if authority.starts_with('[') {
            authority.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
        } else {
            authority.split(':').next().unwrap_or_default().to_string()
        };
        if host.is_empty() {
            return format!("{HIDDEN_URL}{rest}");
        }
        let path = &after[authority_end..];
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let path = if path.is_empty() { "/" } else { path };
        let origin = format!("{}://{authority}", scheme.to_ascii_lowercase());
        let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]");
        if host == self.api_host || loopback || host == "api.orbiters.cc" || host == "dev.api.orbiters.cc" {
            return format!("{origin}{path}{rest}");
        }
        let known = ["orbiters.cc", "vrchat.com", "vrchat.cloud"].iter().any(|k| host == *k || host.ends_with(&format!(".{k}")));
        if known {
            format!("{origin}/{HIDDEN_PATH}{rest}")
        } else {
            format!("{HIDDEN_URL}{rest}")
        }
    }
}

/// `text` cut to `limit` characters at most.
pub fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((at, _)) => text[..at].to_string(),
        None => text.to_string(),
    }
}

/// What is kept of a long text until it is masked: at most `limit` characters, ending before a run of the characters a token
/// is made of (never half a token, which would no longer be recognised), and without the space or quote before it.
pub fn keep(text: &str, limit: usize) -> String {
    let Some((at, _)) = text.char_indices().nth(limit) else { return text.to_string() };
    let head = &text[..at];
    let token = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_' | '~' | '+' | '/' | '=' | '%');
    let start = head.char_indices().rev().take_while(|(_, c)| token(*c)).last().map_or(head.len(), |(i, _)| i);
    head[..start].trim_end_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'').to_string()
}

/// A JSON field's value as it may go: a string of the app's own (a file's name) or masked already as it is, any other masked;
/// a number masked when its field may hold a code or a secret.
fn masked_value(key: &str, value: &str, quote: &str) -> String {
    if let Some(inside) = value.strip_prefix(quote).and_then(|v| v.strip_suffix(quote)).filter(|_| value.len() >= 2 * quote.len()) {
        return if inside.is_empty() || inside == MASKED || own_word(inside) { value.to_string() } else { format!("{quote}{MASKED}{quote}") };
    }
    let key = key.to_ascii_lowercase();
    let secret = ["code", "otp", "pin", "token", "secret", "key", "password", "auth", "id"].iter().any(|k| key.contains(k));
    if secret {
        MASKED.to_string()
    } else {
        value.to_string()
    }
}

/// Every quoted text that is not a JSON field's name masked, read one quoted text after the other (a closing quote is never
/// taken for an opening one): a name, a world, a message.
fn mask_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('"') {
        out.push_str(&rest[..open]);
        let inside_start = open + 1;
        // The closing quote on the same line, not escaped, within a few hundred bytes.
        let mut close = None;
        let mut escaped = false;
        for (i, ch) in rest[inside_start..].char_indices() {
            if ch == '\r' || ch == '\n' || i > 640 {
                break;
            }
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                close = Some(inside_start + i);
                break;
            }
        }
        let Some(close) = close else {
            // No closing quote near: this quote as it is, and on from the next character.
            out.push('"');
            rest = &rest[inside_start..];
            continue;
        };
        let inside = &rest[inside_start..close];
        let key = rest[close + 1..].trim_start().starts_with(':');
        if key || inside.is_empty() || inside == MASKED || own_word(inside) {
            out.push_str(&rest[open..=close]);
        } else {
            out.push('"');
            out.push_str(MASKED);
            out.push('"');
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// A word of the app's own (a file's name with its extension): not a value to mask.
fn own_word(text: &str) -> bool {
    let Some((stem, ext)) = text.rsplit_once('.') else { return false };
    !stem.is_empty()
        && stem.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.'))
        && (1..=8).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn has(text: &str, value: &str) -> bool {
    text.to_ascii_lowercase().contains(&value.to_ascii_lowercase())
}

fn is_common(name: &str) -> bool {
    COMMON_NAMES.iter().any(|c| c.eq_ignore_ascii_case(name))
}

fn before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

fn after(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

fn next_char(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(1, char::len_utf8)
}

/// Each match of `re` in `text` that `f` accepts is replaced by what it gives, up to the end it gives; a match it refuses (a
/// look-behind or look-ahead of the Unity rules that fails) is passed over whole.
fn rewrite(text: &str, re: &Regex, mut f: impl FnMut(&str, &Captures) -> Option<(String, usize)>) -> String {
    let mut out = String::new();
    let (mut last, mut at, mut changed) = (0, 0, false);
    while at <= text.len() {
        let Some(c) = re.captures_at(text, at) else { break };
        let Some(m) = c.get(0) else { break };
        match f(text, &c) {
            Some((with, end)) => {
                out.push_str(&text[last..m.start()]);
                out.push_str(&with);
                last = end.max(m.start());
                at = if end > m.start() { end } else { next_char(text, m.start()) };
                changed = true;
            }
            // A refused match is passed over whole, in one pass: never searched again a character further on (a long line of
            // near matches would take time in the square of its length).
            None if m.end() >= text.len() => break,
            None => at = if m.end() > m.start() { m.end() } else { next_char(text, m.start()) },
        }
    }
    if !changed {
        return text.to_string();
    }
    out.push_str(&text[last..]);
    out
}

/// [`rewrite`] with the whole match replaced.
fn sub(text: &str, re: &Regex, mut f: impl FnMut(&str, &Captures) -> Option<String>) -> String {
    rewrite(text, re, |text, c| {
        let end = c.get(0)?.end();
        f(text, c).map(|with| (with, end))
    })
}

/// "published by Some Name." → "published by [name].": a name up to 64 characters, ended by a full stop, a sign or the line's end.
fn published_by(text: &str) -> String {
    rewrite(text, &rx().published_by, |text, c| {
        let end = c.get(0)?.end();
        let rest = &text[end..];
        let lower = rest.to_ascii_lowercase();
        let word = |w: &str| lower.starts_with(w) && lower[w.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if word("another") || word("a") || word("an") || word("the") || word("you") || rest.starts_with('[') {
            return None;
        }
        let mut name_end = None;
        for (n, (i, ch)) in rest.char_indices().enumerate() {
            if n >= 1 {
                let full_stop = ch == '.' && rest[i + 1..].chars().next().is_none_or(char::is_whitespace);
                if full_stop || matches!(ch, ',' | ';' | ':' | '(' | ')' | '\r' | '\n') {
                    name_end = Some(i);
                    break;
                }
            }
            if n >= 64 {
                break;
            }
        }
        let name_end = name_end.or_else(|| (rest.chars().count() <= 64 && !rest.is_empty()).then_some(rest.len()))?;
        Some((format!("{}{HIDDEN_NAME}", &c[0]), end + name_end))
    })
}

/// A file name at the start of `last` (`Body.fbx`, `x.rs:12`): the Unity tools' `FileName` rule.
fn file_name(last: &str) -> bool {
    let chars: Vec<char> = last.chars().collect();
    if chars.first().is_none_or(|c| c.is_whitespace()) {
        return false;
    }
    for i in 1..chars.len().min(256) {
        if chars[i] == '\n' {
            return false;
        }
        if chars[i] != '.' || !chars.get(i + 1).is_some_and(char::is_ascii_alphabetic) {
            continue;
        }
        let mut j = i + 2;
        while j < chars.len() && j < i + 17 && chars[j].is_ascii_alphanumeric() {
            j += 1;
        }
        if chars.get(j).is_none_or(|c| c.is_whitespace() || matches!(c, ',' | ';' | ')' | ']' | '\'' | '(')) {
            return true;
        }
    }
    false
}

fn trailing_separator(text: &str) -> &str {
    let trimmed = text.trim_end_matches(['\\', '/']);
    &text[trimmed.len()..]
}

/// The folders of an absolute path become `[path]`. A file name right after them stays, with the rest of the line; anything
/// else there is a folder or a name (what follows `Users/` or `home/`) and goes too.
fn hide_path(whole: &str, root: &str, folders: &str, last: &str) -> String {
    if folders.is_empty() && last.trim().is_empty() {
        return whole.to_string();
    }
    let separator = trailing_separator(if folders.is_empty() { root } else { folders });
    if last.starts_with(char::is_whitespace) {
        return format!("{HIDDEN_PATH}{separator}{last}");
    }
    let user_root = root.starts_with('/') && folders.is_empty() || rx().user_root_folder.is_match(folders);
    if !user_root && file_name(last) {
        format!("{HIDDEN_PATH}{separator}{last}")
    } else {
        format!("{HIDDEN_PATH}{}", if last.is_empty() { separator } else { "" })
    }
}

fn hide_windows_paths(text: &str) -> String {
    rewrite(text, &rx().windows_path, |text, c| {
        let m = c.get(0)?;
        if before(text, m.start()).is_some_and(|b| b.is_alphanumeric() || matches!(b, '_' | '%' | ']' | '~')) {
            return None;
        }
        let (root, folders) = (&c[1], &c[2]);
        let mut last = &c[3];
        // Never into the next path: "a\b D:\c" ends before its drive, "a\b %USERPROFILE%" before the folder.
        if let Some(at) = last.find(USER_FOLDER) {
            last = &last[..at];
        }
        if text[m.end()..].starts_with(":\\") || text[m.end()..].starts_with(":/") {
            if let Some(letter) = last.chars().next_back().filter(char::is_ascii_alphabetic) {
                let keep = &last[..last.len() - letter.len_utf8()];
                if keep.is_empty() || keep.ends_with(|c: char| !c.is_alphanumeric()) {
                    last = keep;
                }
            }
        }
        let end = c.get(3).map_or(m.end(), |g| g.start() + last.len());
        Some((hide_path(&text[m.start()..end], root, folders, last), end))
    })
}

fn hide_unix_paths(text: &str) -> String {
    rewrite(text, &rx().unix_path, |text, c| {
        let m = c.get(0)?;
        if before(text, m.start()).is_some_and(|b| b.is_alphanumeric() || matches!(b, '_' | '.' | '~' | '%' | ']' | '-' | ':' | '/')) {
            return None;
        }
        let (root, folders) = (&c[1], &c[2]);
        let mut last = &c[3];
        // Never into the next path ("a/b /c").
        if text[m.end()..].starts_with('/') && last.ends_with(char::is_whitespace) {
            last = last.trim_end();
        }
        let end = c.get(3).map_or(m.end(), |g| g.start() + last.len());
        Some((hide_path(&text[m.start()..end], root, folders, last), end))
    })
}

/// `Assets/A/B/Body.fbx:12` → `Assets/[path]/Body.fbx:12`, with the rest of the line; a file right in `Assets` stays. A folder
/// last ends at its first space: "Assets/A/Temp could not be made" → "Assets/[path] could not be made".
fn hide_asset_folders(text: &str) -> String {
    rewrite(text, &rx().assets_path, |text, c| {
        let m = c.get(0)?;
        if before(text, m.start()).is_some_and(|b| b.is_alphanumeric() || matches!(b, '_' | '.' | '-')) {
            return None;
        }
        let (root, folders, last) = (&c[1], &c[2], &c[3]);
        if folders.is_empty() && (last.is_empty() || file_name(last)) {
            return None;
        }
        let separator = &root[root.len() - 1..];
        let with = if last.starts_with(char::is_whitespace) || file_name(last) {
            format!("{root}{HIDDEN_PATH}{separator}{last}")
        } else {
            match last.find([' ', '\t']) {
                Some(space) => format!("{root}{HIDDEN_PATH}{}", &last[space..]),
                None if last.is_empty() => format!("{root}{HIDDEN_PATH}{separator}"),
                None => format!("{root}{HIDDEN_PATH}"),
            }
        };
        Some((with, m.end()))
    })
}

/// `C:\Users\Jane Doe` as it is written in a text: with doubled or quadrupled backslashes, forward slashes, escaped slashes,
/// `%20` for its spaces, URL-encoded.
fn add_spellings(into: &mut Vec<String>, folder: Option<&str>) {
    let Some(folder) = folder.map(str::trim).filter(|f| f.len() > 3) else { return };
    let trimmed = folder.trim_end_matches(['\\', '/']);
    let back = trimmed.replace('/', "\\");
    let slash = trimmed.replace('\\', "/");
    for spelling in [
        back.replace('\\', "\\\\\\\\"),
        back.replace('\\', "\\\\"),
        back.clone(),
        slash.clone(),
        slash.replace('/', "\\/"),
        slash.replace(' ', "%20"),
        escape_data(&back),
        escape_data(&slash),
    ] {
        if !into.iter().any(|s| s.eq_ignore_ascii_case(&spelling)) {
            into.push(spelling);
        }
    }
    // Longest first: the quadrupled spelling holds the plain one.
    into.sort_by_key(|s| std::cmp::Reverse(s.len()));
}

/// `Uri.EscapeDataString`: everything but letters, digits and `-._~` as `%XX`.
fn escape_data(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Only whole folders: `C:\Users\Jane` is not replaced inside `C:\Users\Janet` or `C:\Users\Jane.old`.
fn replace_folders(text: &str, spellings: &[String], with: &str) -> String {
    let mut text = text.to_string();
    for spelling in spellings {
        let lower_spelling = spelling.to_lowercase();
        if lower_spelling.len() != spelling.len() {
            continue;
        }
        // (A text whose lowercase is of another length is compared as it is.)
        let lower = text.to_lowercase();
        let lower = if lower.len() == text.len() { lower } else { text.clone() };
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        let mut search = 0;
        while let Some(at) = lower.get(search..).and_then(|l| l.find(&lower_spelling)).map(|a| a + search) {
            let end = at + spelling.len();
            let (Some(_), Some(rest)) = (text.get(at..end), text.get(end..)) else { break };
            let mut next = rest.chars();
            let whole = match next.next() {
                Some(c) if c.is_alphanumeric() => false,
                Some('.' | '_' | '-') => !next.next().is_some_and(char::is_alphanumeric),
                _ => true,
            };
            if whole {
                out.push_str(&text[from..at]);
                out.push_str(with);
                from = end;
                search = end;
            } else {
                search = next_char(&text, at);
            }
        }
        if from > 0 {
            out.push_str(&text[from..]);
            text = out;
        }
    }
    text
}

/// A name, its spellings in addresses and as one word (`JaneDoe`, `jane_doe`, `jane.doe`) and its 8.3 short form (`JANEDO~1`);
/// never a common word.
fn name_spellings(name: &str) -> Vec<String> {
    let name = name.trim();
    if name.chars().count() < 3 || is_common(name) {
        return Vec::new();
    }
    let mut out = vec![regex::escape(name)];
    if name.contains(' ') {
        for joined in ["%20", "+", "", "_", ".", "-"] {
            out.push(regex::escape(&name.replace(' ', joined)));
        }
    }
    let short: String = name.to_uppercase().chars().filter(|c| c.is_alphanumeric()).take(6).collect();
    if short.chars().count() >= 3 {
        out.push(format!(r"{}~\d{{1,3}}", regex::escape(&short)));
    }
    out
}

/// One pattern of every spelling, case-insensitive, longest first. Its whole-word check is done by its caller.
fn word_of(mut patterns: Vec<String>) -> Option<Regex> {
    patterns.retain(|p| !p.is_empty());
    patterns.sort_by_key(|p| std::cmp::Reverse(p.len()));
    patterns.dedup();
    if patterns.is_empty() {
        return None;
    }
    Regex::new(&format!("(?i)(?:{})", patterns.join("|"))).ok()
}
