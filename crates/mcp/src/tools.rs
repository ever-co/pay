// SPDX-License-Identifier: Apache-2.0
//! The curated tools (doc 08 §8, spec 007 FR-043): sixteen, each a thin wrapper over one or two
//! REST calls, with hand-written descriptions in the words developers get. Every tool has a REST
//! twin (constitution VII). Money moves only through `open_flow` and `pay_for`, both of which pass
//! through the caller's mandate.

use serde_json::{Value, json};

/// A tool's definition as `tools/list` shows it.
#[derive(Debug, Clone)]
pub struct ToolDef {
    /// `ever_pay_open_flow`, …
    pub name: &'static str,
    /// A short human title.
    pub title: &'static str,
    /// What it does and when to use it.
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub input_schema: Value,
    /// Behaviour hints.
    pub read_only: bool,
    /// Whether it may undo something (closing a flow ends it for good).
    pub destructive: bool,
    /// Whether calling it twice equals calling it once.
    pub idempotent: bool,
}

impl ToolDef {
    /// The `tools/list` entry.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.read_only,
                "destructiveHint": self.destructive,
                "idempotentHint": self.idempotent,
                "openWorldHint": false,
            },
        })
    }
}

/// A decimal amount in major units: `120.00`.
const DECIMAL: &str = "^[0-9]+(\\.[0-9]+)?$";
/// The ISO 8601 durations `for` takes: `P1D`, `PT2H30M`, `PT90S`.
const DURATION: &str = "^P(?:\\d+D)?(?:T(?:\\d+H)?(?:\\d+M)?(?:\\d+S)?)?$";

fn id_prop(prefix: &str, what: &str) -> Value {
    json!({ "type": "string", "pattern": format!("^{prefix}_[0-9A-Za-z]+$"), "description": what })
}

fn rate_prop(what: &str) -> Value {
    json!({
        "type": "object",
        "description": what,
        "properties": {
            "amount": { "type": "string", "pattern": DECIMAL, "description": "A decimal amount in major units, as a string: \"120.00\"." },
            "currency": { "type": "string", "description": "ISO 4217 code; USD only." },
            "per": { "type": "string", "enum": ["second", "minute", "hour", "day", "week"], "description": "The unit of time. There is no month: a month has no fixed length." }
        },
        "required": ["amount", "currency", "per"],
        "additionalProperties": false
    })
}

fn money_prop(what: &str) -> Value {
    json!({
        "type": "object",
        "description": what,
        "properties": {
            "amount": { "type": "string", "pattern": DECIMAL },
            "currency": { "type": "string" }
        },
        "required": ["amount", "currency"],
        "additionalProperties": false
    })
}

fn idem() -> Value {
    json!({ "type": "string", "maxLength": 200, "description": "Optional. Send the same value when retrying the same request so it happens at most once." })
}

fn approval() -> Value {
    json!({ "type": "string", "description": "Only when retrying after a person approved: the one-time value the approval returned." })
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

/// Every tool, sorted by name (deterministic `tools/list`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn definitions() -> Vec<ToolDef> {
    let flow = || {
        obj(
            json!({ "flow": id_prop("flow", "The flow id (flow_…).") }),
            &["flow"],
        )
    };
    let flow_idem = || {
        obj(
            json!({ "flow": id_prop("flow", "The flow id (flow_…)."), "idempotency_key": idem() }),
            &["flow"],
        )
    };
    let mut v = vec![
        ToolDef {
            name: "ever_pay_list_pipes",
            title: "List pipes",
            description: "List the pipes of this account. A pipe is the path a flow's money runs through (for example stripe_direct: the payee is the merchant on their own Stripe account and every second is billed to the payer). Use it to pick a pipe or to see which one is the default.",
            input_schema: obj(json!({}), &[]),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_get_pipe_notes",
            title: "Read a pipe's compliance notes",
            description: "Read the plain-English note for every setting of a pipe: who holds money, how the payer is charged, who pays the provider's processing fee, and any deployment flag a setting needs. Show these to the person before they choose a pipe.",
            input_schema: obj(
                json!({ "pipe": id_prop("pipe", "The pipe id (pipe_…).") }),
                &["pipe"],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_create_payee",
            title: "Create a payee",
            description: "Create a payee: the person, company or service that is paid. A new payee cannot receive money until they connect their own payment account; call ever_pay_connect_payee next.",
            input_schema: obj(
                json!({
                    "name": { "type": "string", "minLength": 1 },
                    "email": { "type": "string", "format": "email" },
                    "country": { "type": "string", "minLength": 2, "maxLength": 2, "description": "ISO 3166 two-letter country code." },
                    "kind": { "type": "string", "enum": ["human", "software", "agent_operator"], "description": "Default human." },
                    "external_id": { "type": "string", "description": "Your own id for this payee." },
                    "idempotency_key": idem()
                }),
                &["name"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "ever_pay_connect_payee",
            title: "Connect a payee's payment account",
            description: "Start connecting a payee's own payment account (their own Stripe account on stripe_direct). Returns a link to send to the payee; the payee completes it themselves. Money lands in that account, never with Ever.",
            input_schema: obj(
                json!({ "payee": id_prop("pye", "The payee id (pye_…)."), "return_url": { "type": "string", "format": "uri" }, "idempotency_key": idem() }),
                &["payee"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "ever_pay_create_payer",
            title: "Create a payer",
            description: "Create a payer: the business or person who pays. A payer needs a saved payment method before a flow can open; call ever_pay_save_payment_method next.",
            input_schema: obj(
                json!({
                    "name": { "type": "string", "minLength": 1 },
                    "email": { "type": "string", "format": "email" },
                    "country": { "type": "string", "minLength": 2, "maxLength": 2 },
                    "external_id": { "type": "string" },
                    "idempotency_key": idem()
                }),
                &["name"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "ever_pay_save_payment_method",
            title: "Save a payer's card or bank account",
            description: "Create a hosted page where the payer saves a card or a US bank account once. Returns a link to send to the payer; card numbers never pass through you or through this tool.",
            input_schema: obj(
                json!({
                    "payer": id_prop("pyr", "The payer id (pyr_…)."),
                    "kind": { "type": "string", "enum": ["card", "us_bank_account"], "description": "Default card." },
                    "return_url": { "type": "string", "format": "uri" },
                    "idempotency_key": idem()
                }),
                &["payer"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "ever_pay_quote_flow",
            title: "Quote a flow",
            description: "Preview a flow before opening it: Ever's fee as an amount per second and per hour, any application fee or surcharge, the provider's processing fee and who pays it, the first charge, and the pipe's notes. Nothing opens and no money moves.",
            input_schema: obj(
                json!({
                    "payer": id_prop("pyr", "The payer id."),
                    "payee": id_prop("pye", "The payee id."),
                    "rate": rate_prop("The rate the payer pays the payee."),
                    "pipe": id_prop("pipe", "Optional. Default: the payer's pipe, else the account's.")
                }),
                &["payer", "payee", "rate"],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_open_flow",
            title: "Open a flow",
            description: "Start paying a payee by the second at a rate, from a payer's saved payment method. With an agent key the flow runs under the key's mandate; above the mandate's threshold the answer asks a person to approve, then you call again with approval_token. Set cap (the most it may ever cost) whenever you can.",
            input_schema: obj(
                json!({
                    "payer": id_prop("pyr", "The payer id."),
                    "payee": id_prop("pye", "The payee id."),
                    "rate": rate_prop("The rate the payer pays the payee."),
                    "cap": money_prop("Optional. The most this flow may ever accrue."),
                    "starts_at": { "type": "string", "format": "date-time", "description": "Optional. A scheduled start (RFC 3339)." },
                    "ends_at": { "type": "string", "format": "date-time", "description": "Optional. When it stops by itself (RFC 3339)." },
                    "time_source": {
                        "type": "object",
                        "description": "Optional. {\"kind\":\"clock\"} (default) or {\"kind\":\"heartbeat\",\"lease\":\"PT60S\"}: a heartbeat flow pauses when heartbeats stop.",
                        "properties": { "kind": { "type": "string", "enum": ["clock", "heartbeat"] }, "lease": { "type": "string" } },
                        "required": ["kind"]
                    },
                    "pipe": id_prop("pipe", "Optional."),
                    "reference": { "type": "string", "description": "Your reference for the work, shown on charges." },
                    "approval_token": approval(),
                    "idempotency_key": idem()
                }),
                &["payer", "payee", "rate"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "ever_pay_pause_flow",
            title: "Pause a flow",
            description: "Pause a flow. A paused flow accrues nothing; time already worked stays payable. Pausing a paused flow changes nothing.",
            input_schema: flow_idem(),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_resume_flow",
            title: "Resume a flow",
            description: "Resume a paused flow. It may authorize the next block of time on the payer's card first; if that fails the answer says what fixes it.",
            input_schema: flow_idem(),
            read_only: false,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_close_flow",
            title: "Close a flow",
            description: "Close a flow for good: the final checkpoint is taken and the payer is charged for exactly the time accrued; any unused authorization is released. A closed flow cannot be reopened.",
            input_schema: flow_idem(),
            read_only: false,
            destructive: true,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_get_flow",
            title: "Read a flow",
            description: "Read a flow: status and why it is paused, the rate, what has accrued and been charged, the fees per second and per hour, the next charge, and the sync a ticker counts from.",
            input_schema: flow(),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_get_next_charge",
            title: "When is the next charge",
            description: "When the next charge happens and up to how much: for one flow (give flow) or across a payer's flows (give payer), with what was charged today and this week.",
            input_schema: json!({
                "type": "object",
                "properties": { "flow": id_prop("flow", "A flow id."), "payer": id_prop("pyr", "A payer id.") },
                "additionalProperties": false,
                "minProperties": 1,
                "maxProperties": 1
            }),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_get_receipts",
            title: "Receipts of a flow",
            description: "Everything a flow was charged and why: each authorization, capture, charge and refund, and each checkpoint with its gross, fees and net.",
            input_schema: flow(),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
        ToolDef {
            name: "ever_pay_pay_for",
            title: "Pay for a bounded piece of work",
            description: "Pay a payee by the second for one bounded piece of work: opens a flow capped at max_amount and, when for is given, ending by itself after that long. Close it with ever_pay_close_flow when the work is done; the payer is charged only for the time used. Runs under the caller's mandate; above it a person must approve.",
            input_schema: obj(
                json!({
                    "payer": id_prop("pyr", "The payer id."),
                    "payee": id_prop("pye", "The payee id."),
                    "rate": rate_prop("The rate."),
                    "max_amount": money_prop("The most this work may cost."),
                    "description": { "type": "string", "minLength": 1, "description": "What the work is (stored as the flow's reference)." },
                    "for": { "type": "string", "pattern": DURATION, "description": "Optional ISO 8601 duration, e.g. PT2H: the flow ends by itself after this long." },
                    "approval_token": approval(),
                    "idempotency_key": idem()
                }),
                &["payer", "payee", "rate", "max_amount", "description"],
            ),
            read_only: false,
            destructive: false,
            idempotent: false,
        },
        ToolDef {
            name: "ever_pay_list_events",
            title: "List events",
            description: "List what happened, newest first (30 days): flow.opened, flow.paused, charge.captured, charge.failed, approval.requested and the rest. Filter by type or by the object it is about.",
            input_schema: obj(
                json!({
                    "type": { "type": "string", "description": "An event type, e.g. flow.paused." },
                    "related": { "type": "string", "description": "An object id, e.g. flow_…" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }),
                &[],
            ),
            read_only: true,
            destructive: false,
            idempotent: true,
        },
    ];
    v.sort_by_key(|t| t.name);
    v
}

/// Arguments that do not fit a tool's input schema: which argument, and what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    /// The argument at fault (`max_amount`, `rate.amount`), or `arguments` for the whole object.
    pub param: String,
    /// What is wrong, in words a model can act on.
    pub message: String,
}

fn invalid(param: &str, what: &str) -> Invalid {
    Invalid {
        param: param.to_string(),
        message: format!("`{param}` {what}"),
    }
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_string()
    } else {
        format!("{at}.{key}")
    }
}

/// Check `args` against a tool's input schema before anything is sent: required arguments, types,
/// unknown arguments, enums, lengths, ranges and patterns, as `definitions` declares them. A schema
/// the server cannot check (an unknown pattern) refuses rather than lets the value through.
pub fn validate(schema: &Value, args: &Value) -> Result<(), Invalid> {
    check(schema, args, "")
}

fn as_count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn check(schema: &Value, v: &Value, at: &str) -> Result<(), Invalid> {
    let name = if at.is_empty() { "arguments" } else { at };
    match schema.get("type").and_then(Value::as_str) {
        Some("object") => {
            let Some(m) = v.as_object() else {
                return Err(invalid(name, "must be an object"));
            };
            let props = schema.get("properties").and_then(Value::as_object);
            let required = schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str);
            for r in required {
                if m.get(r).is_none_or(Value::is_null) {
                    return Err(invalid(&join(at, r), "is required"));
                }
            }
            if let Some(n) = schema.get("minProperties").and_then(Value::as_u64)
                && as_count(m.len()) < n
            {
                return Err(invalid(name, &format!("needs at least {n} argument(s)")));
            }
            if let Some(n) = schema.get("maxProperties").and_then(Value::as_u64)
                && as_count(m.len()) > n
            {
                return Err(invalid(name, &format!("takes at most {n} argument(s)")));
            }
            let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
            for (k, x) in m {
                match props.and_then(|p| p.get(k)) {
                    Some(ps) if !x.is_null() => check(ps, x, &join(at, k))?,
                    Some(_) => {}
                    None if closed => {
                        return Err(invalid(&join(at, k), "is not an argument of this tool"));
                    }
                    None => {}
                }
            }
            Ok(())
        }
        Some("string") => {
            let Some(s) = v.as_str() else {
                return Err(invalid(name, "must be a string"));
            };
            if let Some(options) = schema.get("enum").and_then(Value::as_array)
                && !options.iter().any(|o| o.as_str() == Some(s))
            {
                let words: Vec<&str> = options.iter().filter_map(Value::as_str).collect();
                return Err(invalid(
                    name,
                    &format!("must be one of {}", words.join(", ")),
                ));
            }
            let len = as_count(s.chars().count());
            if let Some(n) = schema.get("minLength").and_then(Value::as_u64)
                && len < n
            {
                return Err(invalid(name, &format!("must be at least {n} character(s)")));
            }
            if let Some(n) = schema.get("maxLength").and_then(Value::as_u64)
                && len > n
            {
                return Err(invalid(name, &format!("must be at most {n} characters")));
            }
            if let Some(p) = schema.get("pattern").and_then(Value::as_str) {
                match matches_pattern(p, s) {
                    Some((true, _)) => {}
                    Some((false, hint)) => return Err(invalid(name, &hint)),
                    None => return Err(invalid(name, "cannot be checked by this server")),
                }
            }
            Ok(())
        }
        Some("integer") => {
            let Some(n) = v.as_i64() else {
                return Err(invalid(name, "must be a whole number"));
            };
            if let Some(min) = schema.get("minimum").and_then(Value::as_i64)
                && n < min
            {
                return Err(invalid(name, &format!("must be at least {min}")));
            }
            if let Some(max) = schema.get("maximum").and_then(Value::as_i64)
                && n > max
            {
                return Err(invalid(name, &format!("must be at most {max}")));
            }
            Ok(())
        }
        Some("boolean") if !v.is_boolean() => Err(invalid(name, "must be true or false")),
        Some("array") if !v.is_array() => Err(invalid(name, "must be a list")),
        _ => Ok(()),
    }
}

/// The patterns `definitions` uses, checked without a regular-expression engine: an id
/// (`^pye_[0-9A-Za-z]+$`), a decimal amount and an ISO 8601 duration. `None` for any other pattern.
fn matches_pattern(pattern: &str, s: &str) -> Option<(bool, String)> {
    if let Some(prefix) = pattern
        .strip_prefix('^')
        .and_then(|p| p.strip_suffix("_[0-9A-Za-z]+$"))
        && !prefix.is_empty()
        && prefix.bytes().all(|b| b.is_ascii_lowercase())
    {
        let ok = s
            .strip_prefix(prefix)
            .and_then(|r| r.strip_prefix('_'))
            .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric()));
        return Some((
            ok,
            format!("must be an id that starts with {prefix}_ (like {prefix}_01J…)"),
        ));
    }
    match pattern {
        DECIMAL => {
            let (whole, frac) = s.split_once('.').unwrap_or((s, "0"));
            let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
            Some((
                digits(whole) && digits(frac),
                "must be a decimal amount written as a string, like \"120.00\"".to_string(),
            ))
        }
        DURATION => Some((
            is_duration_form(s),
            "must be an ISO 8601 duration, like PT2H or P1DT30M".to_string(),
        )),
        _ => None,
    }
}

/// `P[nD][T[nH][nM][nS]]`, units in that order.
fn is_duration_form(s: &str) -> bool {
    fn unit(s: &str, u: u8) -> &str {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 && s.as_bytes().get(n) == Some(&u) {
            &s[n + 1..]
        } else {
            s
        }
    }
    let Some(rest) = s.strip_prefix('P') else {
        return false;
    };
    let mut rest = unit(rest, b'D');
    if let Some(t) = rest.strip_prefix('T') {
        rest = unit(unit(unit(t, b'H'), b'M'), b'S');
    }
    rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patterns(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                if let Some(p) = m.get("pattern").and_then(Value::as_str) {
                    out.push(p.to_string());
                }
                m.values().for_each(|x| patterns(x, out));
            }
            Value::Array(a) => a.iter().for_each(|x| patterns(x, out)),
            _ => {}
        }
    }

    #[test]
    fn every_pattern_the_tools_declare_can_be_checked() {
        let mut all = vec![];
        for t in definitions() {
            patterns(&t.input_schema, &mut all);
        }
        assert!(!all.is_empty());
        for p in all {
            assert!(matches_pattern(&p, "x").is_some(), "{p}");
        }
    }

    #[test]
    fn patterns_match_like_the_regular_expressions() {
        let id = "^pye_[0-9A-Za-z]+$";
        for (s, ok) in [
            ("pye_01J", true),
            ("pye_", false),
            ("pyr_01J", false),
            ("pye_01J/..", false),
            ("xpye_1", false),
        ] {
            assert_eq!(matches_pattern(id, s).map(|m| m.0), Some(ok), "{s}");
        }
        for (s, ok) in [
            ("120.00", true),
            ("1", true),
            ("1.", false),
            (".5", false),
            ("-1", false),
            ("1e3", false),
            ("", false),
        ] {
            assert_eq!(matches_pattern(DECIMAL, s).map(|m| m.0), Some(ok), "{s}");
        }
        for (s, ok) in [
            ("PT2H", true),
            ("P1DT30M", true),
            ("PT90S", true),
            ("P", true),
            ("PT", true),
            ("P1M", false),
            ("PT1S1H", false),
            ("2h", false),
            ("P-1D", false),
        ] {
            assert_eq!(matches_pattern(DURATION, s).map(|m| m.0), Some(ok), "{s}");
        }
        assert_eq!(matches_pattern("^[a-z]+$", "abc"), None);
    }

    fn schema(name: &str) -> Value {
        definitions()
            .into_iter()
            .find(|t| t.name == name)
            .map(|t| t.input_schema)
            .unwrap_or_default()
    }

    #[test]
    fn arguments_are_checked_against_the_schema() {
        let pay_for = schema("ever_pay_pay_for");
        let good = json!({ "payer": "pyr_1", "payee": "pye_1", "rate": { "amount": "1.00", "currency": "USD", "per": "hour" }, "max_amount": { "amount": "5.00", "currency": "USD" }, "description": "x" });
        assert_eq!(validate(&pay_for, &good), Ok(()));
        let mut no_cap = good.clone();
        no_cap["max_amount"] = Value::Null;
        assert_eq!(
            validate(&pay_for, &no_cap).map_err(|e| e.param),
            Err("max_amount".to_string())
        );
        let mut number = good.clone();
        number["rate"]["amount"] = json!(1.5);
        assert_eq!(
            validate(&pay_for, &number).map_err(|e| e.param),
            Err("rate.amount".to_string())
        );
        let mut extra = good.clone();
        extra["surprise"] = json!(true);
        assert!(validate(&pay_for, &extra).is_err());
        let mut per = good.clone();
        per["rate"]["per"] = json!("month");
        assert!(validate(&pay_for, &per).is_err());
        let mut bad_id = good;
        bad_id["payee"] = json!("pye_1/../../api_keys");
        assert!(validate(&pay_for, &bad_id).is_err());
        assert!(validate(&pay_for, &json!([])).is_err());
        let next = schema("ever_pay_get_next_charge");
        assert!(validate(&next, &json!({})).is_err());
        assert!(validate(&next, &json!({ "flow": "flow_1", "payer": "pyr_1" })).is_err());
        assert_eq!(validate(&next, &json!({ "flow": "flow_1" })), Ok(()));
        let events = schema("ever_pay_list_events");
        assert!(validate(&events, &json!({ "limit": 0 })).is_err());
        assert!(validate(&events, &json!({ "limit": "5" })).is_err());
        assert_eq!(validate(&events, &json!({ "limit": 5 })), Ok(()));
    }
}
