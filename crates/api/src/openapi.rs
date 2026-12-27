// SPDX-License-Identifier: Apache-2.0
//! The OpenAPI 3.1 document, generated from the route table so the two cannot drift (spec 004
//! US7, FR-031). `ever-pay-server openapi` writes it to `contracts/openapi/ever-pay.v1.json`, which CI
//! compares against a fresh generation (the drift check). The fee display contract (FR-038) is a
//! test here: no schema property is a percentage, basis-point or rate-of-rate field.

use serde_json::{Map, Value, json};

use crate::routes::{Auth, table};

fn params(path: &str) -> Vec<Value> {
    path.split('/')
        .filter_map(|seg| seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
        .map(|name| json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } }))
        .collect()
}

fn components() -> Value {
    json!({
        "securitySchemes": {
            "bearer": { "type": "http", "scheme": "bearer", "description": "sk_/rk_/pk_ keys, test or live" },
            "session": { "type": "apiKey", "in": "cookie", "name": "ever_pay_session" }
        },
        "schemas": {
            "Money": { "type": "object", "required": ["amount", "currency"], "properties": { "amount": { "type": "string", "description": "decimal string in major units, exact" }, "currency": { "type": "string" }, "minor": { "type": "integer" } } },
            "Rate": { "type": "object", "required": ["amount", "currency", "per"], "properties": { "amount": { "type": "string" }, "currency": { "type": "string" }, "per": { "type": "string", "enum": ["second", "minute", "hour", "day", "week"] }, "rate_exact": { "$ref": "#/components/schemas/RateExact" } } },
            "RateExact": { "type": "object", "properties": { "num": { "type": "string", "description": "nanominor" }, "den": { "type": "string", "description": "nanoseconds" } } },
            "FeeRate": { "type": "object", "description": "a fee that is a rate: shown per second and per hour, never as a fraction of anything", "properties": { "per_second": { "type": "string" }, "per_hour": { "type": "string" }, "currency": { "type": "string" }, "rate_exact": { "$ref": "#/components/schemas/RateExact" }, "to": { "type": "string" } } },
            "Sync": { "type": "object", "properties": { "flow": { "type": "string" }, "settled": { "type": "string" }, "residue_nano": { "type": "string" }, "rate": { "$ref": "#/components/schemas/RateExact" }, "currency": { "type": "string" }, "state": { "type": "string", "enum": ["accruing", "paused"] }, "settled_through": { "type": "string", "format": "date-time" }, "stops_at": { "type": ["string", "null"], "format": "date-time" }, "server_now": { "type": "string", "format": "date-time" } } },
            "Flow": { "type": "object", "properties": {
                "id": { "type": "string" }, "object": { "const": "flow" }, "payer": { "type": "string" }, "payee": { "type": "string" }, "pipe": { "type": "string" },
                "status": { "type": "string", "enum": ["scheduled", "active", "paused", "frozen", "closed"] },
                "paused_reason": { "type": ["string", "null"] }, "rate": { "$ref": "#/components/schemas/Rate" }, "rate_exact": { "$ref": "#/components/schemas/RateExact" },
                "accrued": { "type": "object" }, "charged": { "type": "object" }, "next_charge": { "type": ["object", "null"] },
                "fees": { "type": "object", "properties": { "ever": { "$ref": "#/components/schemas/FeeRate" }, "application": { "$ref": "#/components/schemas/FeeRate" }, "surcharge": { "$ref": "#/components/schemas/FeeRate" }, "rail": { "type": "array", "items": { "type": "object", "properties": { "event": { "type": "string" }, "amount": { "type": "string" }, "currency": { "type": "string" }, "paid_by": { "type": "string" }, "note": { "type": "string" } } } } } },
                "sync": { "$ref": "#/components/schemas/Sync" } } },
            "Pipe": { "type": "object", "properties": { "id": { "type": "string" }, "funding_shape": { "type": "string" }, "holding_level": { "type": "string" }, "funding_modes": { "type": "array", "items": { "type": "string" } }, "compliance_notes": { "type": "array", "items": { "type": "object" } }, "flags_required": { "type": "array", "items": { "type": "string" } } } },
            "Problem": { "type": "object", "description": "RFC 9457", "properties": { "type": { "type": "string" }, "title": { "type": "string" }, "status": { "type": "integer" }, "detail": { "type": "string" }, "slug": { "type": "string" }, "param": { "type": "string" } } },
            "List": { "type": "object", "properties": { "object": { "const": "list" }, "data": { "type": "array", "items": {} }, "has_more": { "type": "boolean" }, "next_cursor": { "type": ["string", "null"] } } }
        }
    })
}

/// The document.
#[must_use]
pub fn openapi() -> Value {
    let mut paths: Map<String, Value> = Map::new();
    let mut routes: Vec<(String, String, String, String, Auth)> = table()
        .into_iter()
        .map(|r| {
            (
                r.path.to_string(),
                r.method.to_lowercase(),
                r.summary.to_string(),
                r.tag.to_string(),
                r.auth,
            )
        })
        .collect();
    routes.push(("/v1/live".into(), "get".into(), "The live stream (SSE): `sync` and `event` frames; `?topics=flow:…,payee:…,payer:…,account`".into(), "Live".into(), Auth::Key));
    for (path, method, summary, tag, auth) in routes {
        let entry = paths.entry(path.clone()).or_insert_with(|| json!({}));
        let mut op = json!({
            "summary": summary,
            "tags": [tag],
            "operationId": format!("{method}_{}", path.trim_start_matches('/').replace(['/', '{', '}'], "_").replace("__", "_")),
            "parameters": params(&path),
            "responses": {
                "200": { "description": "OK", "content": { "application/json": { "schema": {} } } },
                "default": { "description": "A problem", "content": { "application/problem+json": { "schema": { "$ref": "#/components/schemas/Problem" } } } }
            }
        });
        if auth == Auth::Key {
            op["security"] = json!([{ "bearer": [] }, { "session": [] }]);
        }
        if method == "post" {
            if let Value::Array(p) = &mut op["parameters"] {
                p.push(json!({ "name": "Idempotency-Key", "in": "header", "required": false, "schema": { "type": "string", "maxLength": 255 } }));
            }
            op["requestBody"] = json!({ "required": false, "content": { "application/json": { "schema": { "type": "object" } } } });
        }
        if path.starts_with("/v1/flows") && (path.ends_with("/flows") || path.ends_with("/{id}")) {
            op["responses"]["200"]["content"]["application/json"]["schema"] =
                json!({ "$ref": "#/components/schemas/Flow" });
        }
        if let Value::Object(m) = entry {
            m.insert(method, op);
        }
    }
    json!({
        "openapi": "3.1.0",
        "info": { "title": "Ever Pay API", "version": crate::API_VERSION, "description": "Streaming money for time: open a flow from a payer to a payee at a rate; money accrues to the second; on stripe_direct the payer's saved card or bank account is charged on the payee's own account for the seconds worked. Fees are amounts per second and per hour, never percentages.", "license": { "name": "Apache-2.0" } },
        "servers": [{ "url": "https://pay-app.ever.co" }, { "url": "http://localhost:8790" }],
        "paths": paths,
        "components": components(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(v: &Value, path: &str, bad: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    let lk = k.to_lowercase();
                    if ["percent", "percentage", "bps", "basis_point", "fee_rate_of"]
                        .iter()
                        .any(|w| lk.contains(w))
                    {
                        bad.push(format!("{path}.{k}"));
                    }
                    walk(x, &format!("{path}.{k}"), bad);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, path, bad)),
            Value::String(s) if s.contains('%') && path.contains("schemas") => {
                bad.push(format!("{path} = {s}"))
            }
            _ => {}
        }
    }

    #[test]
    fn no_fee_field_is_a_percentage() {
        let mut bad = vec![];
        walk(&openapi(), "", &mut bad);
        assert!(
            bad.is_empty(),
            "percentage-shaped fields in the public schema: {bad:?}"
        );
    }

    #[test]
    fn known_dirty_control_for_the_fee_check() {
        let mut bad = vec![];
        walk(
            &json!({ "components": { "schemas": { "X": { "properties": { "fee_percentage": {} } } } } }),
            "",
            &mut bad,
        );
        assert!(!bad.is_empty());
    }

    #[test]
    fn every_route_has_a_unique_operation() {
        let doc = openapi();
        let mut seen = std::collections::HashSet::new();
        for (_, ops) in doc["paths"].as_object().cloned().unwrap_or_default() {
            for (_, op) in ops.as_object().cloned().unwrap_or_default() {
                let id = op["operationId"].as_str().unwrap_or_default().to_string();
                assert!(seen.insert(id.clone()), "duplicate operationId {id}");
            }
        }
        assert!(seen.len() > 80);
    }
}
