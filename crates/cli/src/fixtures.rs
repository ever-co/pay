// SPDX-License-Identifier: Apache-2.0
//! Fixture files (Stripe's format, doc 08 §6): a list of requests run in order, where a later
//! request may refer to an earlier response with `${name:path}` (`${payee:id}`,
//! `${flow:fees.ever.per_hour}`, `${list:data.0.id}`) or to the environment with `${.env:VAR}`.
//!
//! A fixture file can come from anywhere, so it is not trusted: `${.env:VAR}` reads only a
//! variable named `EVER_PAY_FIXTURE_…` or one the user named with `--allow-env VAR`, and every
//! path, after its references are filled in, must be an API path under `/v1/` (the client then
//! checks the request stays on the API's origin).
//!
//! ```json
//! { "_meta": { "template_version": 0 },
//!   "fixtures": [
//!     { "name": "payee", "path": "/v1/payees", "method": "post", "params": { "name": "Alice" } },
//!     { "name": "connect", "path": "/v1/payees/${payee:id}/connect/sessions", "method": "post" } ] }
//! ```

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

/// One request of a fixture file.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Fixture {
    /// The name later fixtures refer to.
    pub(crate) name: String,
    /// `/v1/…`, may contain references.
    pub(crate) path: String,
    /// `get`, `post`, `patch`, `delete` (default `post`).
    #[serde(default = "post")]
    pub(crate) method: String,
    /// The body (POST/PATCH) or query (GET), may contain references.
    #[serde(default)]
    pub(crate) params: Value,
}

fn post() -> String {
    "post".into()
}

/// A fixture file.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct FixtureFile {
    /// The requests, in order.
    pub(crate) fixtures: Vec<Fixture>,
}

/// Walk a dot path (`fees.ever.per_hour`, `data.0.id`) into a value.
pub(crate) fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .filter(|s| !s.is_empty())
        .try_fold(v, |cur, seg| match cur {
            Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get(i)),
            Value::Object(m) => m.get(seg),
            _ => None,
        })
}

/// The prefix of the environment variables a fixture may read without `--allow-env`.
pub(crate) const ENV_PREFIX: &str = "EVER_PAY_FIXTURE_";

/// What `${.env:VAR}` may read: variables named `EVER_PAY_FIXTURE_…`, and the ones the user named
/// with `--allow-env`. Never `EVER_PAY_KEY`, never anything else in the environment.
pub(crate) struct Env<'a> {
    /// The names given with `--allow-env`.
    pub(crate) allowed: &'a [String],
    /// Reads a variable (the process environment, or a closure in tests).
    pub(crate) read: &'a dyn Fn(&str) -> Option<String>,
}

impl Env<'_> {
    fn get(&self, name: &str) -> Result<String, String> {
        if !(name.starts_with(ENV_PREFIX) || self.allowed.iter().any(|a| a == name)) {
            return Err(format!(
                "the fixture reads the environment variable {name}, which it may not: name it with `--allow-env {name}`, or use a variable named {ENV_PREFIX}…"
            ));
        }
        (self.read)(name).ok_or_else(|| format!("the environment variable {name} is not set"))
    }
}

/// Check a request path after its references are filled in: an API path under `/v1/` that does
/// not climb out of it (`..`, encoded or not), with no backslash, space or control character.
pub(crate) fn check_path(path: &str) -> Result<(), String> {
    let route = path.split(['?', '#']).next().unwrap_or_default();
    let lower = route.to_ascii_lowercase();
    let ok = path.starts_with("/v1/")
        && !route.split('/').any(|seg| seg == ".." || seg == ".")
        && !route.contains("//")
        && !lower.contains("%2e")
        && !lower.contains("%2f")
        && !lower.contains("%5c")
        && !path
            .chars()
            .any(|c| c == '\\' || c.is_whitespace() || c.is_control());
    if ok {
        Ok(())
    } else {
        Err("a fixture path must be an API path under /v1/ (like /v1/payees), with no `..`".into())
    }
}

fn resolve(
    reference: &str,
    done: &BTreeMap<String, Value>,
    env: &Env<'_>,
) -> Result<Value, String> {
    let (name, path) = reference
        .split_once(':')
        .ok_or_else(|| format!("`${{{reference}}}` is not `${{name:path}}`"))?;
    if name == ".env" {
        return env.get(path).map(Value::String);
    }
    let base = done
        .get(name)
        .ok_or_else(|| format!("`${{{reference}}}` refers to `{name}`, which has not run yet"))?;
    lookup(base, path)
        .cloned()
        .ok_or_else(|| format!("`{name}` has nothing at `{path}`"))
}

/// Replace every `${…}` in a string. A string that is exactly one reference becomes the referenced
/// value itself (a number stays a number).
pub(crate) fn substitute_str(
    s: &str,
    done: &BTreeMap<String, Value>,
    env: &Env<'_>,
) -> Result<Value, String> {
    if let Some(inner) = s.strip_prefix("${").and_then(|r| r.strip_suffix('}'))
        && !inner.contains("${")
        && !inner.contains('}')
    {
        return resolve(inner, done, env);
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find('}')
            .ok_or_else(|| format!("unclosed reference in `{s}`"))?;
        match resolve(&after[..end], done, env)? {
            Value::String(v) => out.push_str(&v),
            other => out.push_str(&other.to_string()),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(Value::String(out))
}

/// Replace references everywhere inside a value.
pub(crate) fn substitute(
    v: &Value,
    done: &BTreeMap<String, Value>,
    env: &Env<'_>,
) -> Result<Value, String> {
    Ok(match v {
        Value::String(s) => substitute_str(s, done, env)?,
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|x| substitute(x, done, env))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| Ok((k.clone(), substitute(x, done, env)?)))
                .collect::<Result<_, String>>()?,
        ),
        other => other.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn references_resolve_into_strings_and_values() -> Result<(), String> {
        let mut done = BTreeMap::new();
        done.insert(
            "payee".to_string(),
            json!({ "id": "pye_1", "n": 3, "list": { "data": [{ "id": "x0" }] } }),
        );
        let read = |k: &str| (k == "HOME_URL").then(|| "http://h".to_string());
        let allowed = ["HOME_URL".to_string(), "UNSET".to_string()];
        let env = Env {
            allowed: &allowed,
            read: &read,
        };
        assert_eq!(
            substitute_str("/v1/payees/${payee:id}/connect/sessions", &done, &env)?,
            json!("/v1/payees/pye_1/connect/sessions")
        );
        assert_eq!(substitute_str("${payee:n}", &done, &env)?, json!(3));
        assert_eq!(
            substitute_str("${payee:list.data.0.id}", &done, &env)?,
            json!("x0")
        );
        assert_eq!(
            substitute_str("${.env:HOME_URL}/back", &done, &env)?,
            json!("http://h/back")
        );
        let v = substitute(
            &json!({ "payee": "${payee:id}", "rate": { "amount": "1.00" }, "tags": ["${payee:id}"] }),
            &done,
            &env,
        )?;
        assert_eq!(
            v,
            json!({ "payee": "pye_1", "rate": { "amount": "1.00" }, "tags": ["pye_1"] })
        );
        assert!(substitute_str("${flow:id}", &done, &env).is_err());
        assert!(substitute_str("${payee:nope}", &done, &env).is_err());
        assert!(substitute_str("${.env:UNSET}", &done, &env).is_err());
        assert!(substitute_str("${payee:id", &done, &env).is_err());
        Ok(())
    }

    #[test]
    fn the_environment_is_read_only_where_allowed() -> Result<(), String> {
        let read = |k: &str| Some(format!("value-of-{k}"));
        let none: [String; 0] = [];
        let env = Env {
            allowed: &none,
            read: &read,
        };
        let done = BTreeMap::new();
        for name in [
            "EVER_PAY_KEY",
            "HOME",
            "AWS_SECRET_ACCESS_KEY",
            "DEMO_SECRET",
        ] {
            let e = substitute_str(&format!("x${{.env:{name}}}"), &done, &env)
                .err()
                .unwrap_or_default();
            assert!(e.contains("--allow-env"), "{name}: {e}");
            assert!(!e.contains("value-of"), "the value never shows");
        }
        assert_eq!(
            substitute_str("${.env:EVER_PAY_FIXTURE_NAME}", &done, &env)?,
            json!("value-of-EVER_PAY_FIXTURE_NAME")
        );
        let allowed = ["DEMO_SECRET".to_string()];
        let env = Env {
            allowed: &allowed,
            read: &read,
        };
        assert_eq!(
            substitute_str("${.env:DEMO_SECRET}", &done, &env)?,
            json!("value-of-DEMO_SECRET")
        );
        Ok(())
    }

    #[test]
    fn paths_stay_under_v1() {
        for ok in [
            "/v1/payees",
            "/v1/payees/pye_1/connect/sessions",
            "/v1/flows?status=active&x=a/../b",
        ] {
            assert_eq!(check_path(ok), Ok(()), "{ok}");
        }
        for bad in [
            // the userinfo trick that would send the key to another host
            "@127.0.0.1:63494/collect?demo=x",
            "//evil.example/v1/x",
            "/v1/../auth/me",
            "/v1/payees/../../x",
            "/v1/%2e%2e/x",
            "/v1/payees%2F..%2F..",
            "/v1//payees",
            "/auth/me",
            "v1/payees",
            "/v1/\\evil",
            "/v1/payees x",
            "",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_parses_with_defaults() -> Result<(), String> {
        let f: FixtureFile = serde_json::from_value(json!({ "_meta": { "template_version": 0 }, "fixtures": [{ "name": "a", "path": "/v1/payees", "params": { "name": "A" } }] })).map_err(|e| e.to_string())?;
        assert_eq!(f.fixtures[0].method, "post");
        Ok(())
    }
}
