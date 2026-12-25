use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use tm_db::analytics::{
    DrivesFilter, get_battery_health_v2, get_frequent_places_ext, get_monthly_report_ext,
    list_charges, list_drives,
};
use tm_db::extensions::{collapse_repark_drive_rows, get_year_review, verify_device_token_hash};
use tm_db::queries::{get_global_settings, list_cars_with_settings};

use crate::actor::AppState;
use crate::device_auth::{extract_bearer_token, sha256_hex};

const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_LIST_LIMIT: usize = 50;

#[derive(Deserialize)]
pub struct JsonRpcReq {
    #[allow(dead_code)]
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn rpc_ok(id: Value, result: Value) -> Response {
    (
        StatusCode::OK,
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        })),
    )
        .into_response()
}

fn rpc_err(id: Value, code: i64, message: &str) -> Response {
    (
        StatusCode::OK,
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        })),
    )
        .into_response()
}

pub fn clamp_limit(raw: Option<u64>, default_val: usize) -> usize {
    raw.map(|v| v as usize)
        .unwrap_or(default_val)
        .clamp(1, MAX_LIST_LIMIT)
}

/// Recursively strips sensitive location and vehicle identifier keys before
/// returning any payload to external MCP clients.
pub fn sanitize_mcp_value(val: Value) -> Value {
    const BLOCKED: &[&str] = &[
        "vin",
        "eid",
        "vid",
        "latitude",
        "longitude",
        "lat",
        "lon",
        "lng",
        "start_lat",
        "start_lon",
        "end_lat",
        "end_lon",
        "start_path",
        "end_path",
        "token",
        "access",
        "refresh",
    ];
    match val {
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                let kl = k.to_ascii_lowercase();
                if BLOCKED.iter().any(|b| *b == kl) {
                    continue;
                }
                out.insert(k, sanitize_mcp_value(v));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(sanitize_mcp_value).collect()),
        other => other,
    }
}

pub fn tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "list_vehicles",
                "description": "List configured vehicles without VIN or GPS coordinates.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
            },
            {
                "name": "get_vehicle_status",
                "description": "Get live vehicle state, battery level, range, and temperatures (no coordinates or VIN).",
                "inputSchema": {
                    "type": "object",
                    "properties": { "car_id": { "type": "integer" } },
                    "required": ["car_id"]
                }
            },
            {
                "name": "list_drives",
                "description": "List recent drives (max 50, respects re-park collapsing setting, no GPS coordinates).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "car_id": { "type": "integer" },
                        "days": { "type": "integer", "minimum": 1, "maximum": 365 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "required": ["car_id"]
                }
            },
            {
                "name": "list_charges",
                "description": "List recent charging sessions with energy added and cost (max 50).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "car_id": { "type": "integer" },
                        "days": { "type": "integer", "minimum": 1, "maximum": 365 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "required": ["car_id"]
                }
            },
            {
                "name": "get_battery_health",
                "description": "Get usable capacity, degradation rate, and 100k/200k/80% projections.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "car_id": { "type": "integer" } },
                    "required": ["car_id"]
                }
            },
            {
                "name": "get_monthly_report",
                "description": "Get monthly driving/charging summary and 12-month trend.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "car_id": { "type": "integer" },
                        "month": { "type": "string", "description": "YYYY-MM" },
                        "tz_offset": { "type": "integer", "description": "UTC offset in minutes" }
                    },
                    "required": ["car_id"]
                }
            },
            {
                "name": "get_year_in_review",
                "description": "Get annual driving/charging recap, streaks, records, and battery snapshot.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "car_id": { "type": "integer" },
                        "year": { "type": "integer" },
                        "tz_offset": { "type": "integer" }
                    },
                    "required": ["car_id"]
                }
            },
            {
                "name": "get_frequent_places",
                "description": "Get top visited places with arrival counts and charging totals (no coordinates).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "car_id": { "type": "integer" },
                        "days": { "type": "integer", "minimum": 1, "maximum": 365 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "required": ["car_id"]
                }
            }
        ]
    })
}

pub async fn mcp_method_not_allowed() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({ "error": "Use POST /mcp with JSON-RPC 2.0" })),
    )
        .into_response()
}

fn check_basic_auth(header_val: &str, expected_user: &str, expected_pass: &str) -> bool {
    use base64::Engine as _;
    if header_val.len() < 6 || !header_val.as_bytes()[..6].eq_ignore_ascii_case(b"basic ") {
        return false;
    }
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(header_val[6..].trim()) else {
        return false;
    };
    let Some(colon) = decoded.iter().position(|&b| b == b':') else {
        return false;
    };
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"teslamate-rs-basic-auth");
    let u_ok = ring::hmac::verify(&key, &decoded[..colon], ring::hmac::sign(&key, expected_user.as_bytes()).as_ref()).is_ok();
    let p_ok = ring::hmac::verify(&key, &decoded[colon + 1..], ring::hmac::sign(&key, expected_pass.as_bytes()).as_ref()).is_ok();
    u_ok & p_ok
}

pub async fn mcp_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let prefs = state.feature_prefs.read().await.clone();
    if !prefs.mcp_enabled {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "MCP server is disabled" })),
        )
            .into_response();
    }

    let auth_hdr = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let basic_pass = state
        .config
        .auth_password
        .as_deref()
        .filter(|s| !s.is_empty());

    if prefs.mcp_require_token {
        let Some(tok) = extract_bearer_token(auth_hdr) else {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer realm=\"TeslaMate-RS MCP\"")],
                Json(json!({ "error": "Valid Bearer token required" })),
            )
                .into_response();
        };
        if !prefs.device_tokens_enabled {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Device tokens are disabled" })),
            )
                .into_response();
        }
        let hash = sha256_hex(tok.as_bytes());
        let verified_scope = if let Some((_, scope)) = state.verified_tokens.get(&hash) {
            Some(scope)
        } else if let Ok(Some((tid, _, scope))) = verify_device_token_hash(&state.pool, &hash).await {
            state.verified_tokens.insert(hash, tid, scope.clone());
            Some(scope)
        } else {
            None
        };
        if !matches!(verified_scope.as_deref(), Some("mcp" | "readonly")) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer realm=\"TeslaMate-RS MCP\"")],
                Json(json!({ "error": "Invalid or revoked Bearer token" })),
            )
                .into_response();
        }
    } else if let Some(expected_pass) = basic_pass {
        let expected_user = if state.config.auth_username.trim().is_empty() {
            "admin"
        } else {
            state.config.auth_username.as_str()
        };
        let bearer_ok = if prefs.device_tokens_enabled {
            if let Some(tok) = extract_bearer_token(auth_hdr) {
                let hash = sha256_hex(tok.as_bytes());
                if let Some((_, scope)) = state.verified_tokens.get(&hash) {
                    scope == "mcp" || scope == "readonly"
                } else if let Ok(Some((tid, _, scope))) =
                    verify_device_token_hash(&state.pool, &hash).await
                {
                    let ok = scope == "mcp" || scope == "readonly";
                    state.verified_tokens.insert(hash, tid, scope);
                    ok
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        let basic_ok = check_basic_auth(auth_hdr, expected_user, expected_pass);
        if !(bearer_ok || basic_ok) {
            return (
                StatusCode::UNAUTHORIZED,
                [(
                    header::WWW_AUTHENTICATE,
                    "Bearer realm=\"TeslaMate-RS MCP\", Basic realm=\"TeslaMate-RS\"",
                )],
                Json(json!({ "error": "Authentication required" })),
            )
                .into_response();
        }
    } else {
        // Fail closed when both `mcp_require_token` is disabled and `AUTH_PASSWORD` is unset
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer realm=\"TeslaMate-RS MCP\"")],
            Json(json!({ "error": "MCP requires either mcp_require_token=true or AUTH_PASSWORD configured" })),
        )
            .into_response();
    }

    let req: JsonRpcReq = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                })),
            )
                .into_response();
        }
    };

    let id = req.id.clone().unwrap_or(Value::Null);
    match req.method.as_str() {
        "initialize" => rpc_ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "teslamate-rs",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "notifications/initialized" => StatusCode::ACCEPTED.into_response(),
        "ping" => rpc_ok(id, json!({})),
        "tools/list" => rpc_ok(id, tool_definitions()),
        "tools/call" => {
            let name = req.params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(&state, &prefs, name, &args).await {
                Ok(data) => {
                    let safe = sanitize_mcp_value(data);
                    let text = serde_json::to_string_pretty(&safe).unwrap_or_else(|_| "{}".into());
                    rpc_ok(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }),
                    )
                }
                Err(msg) => rpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }),
                ),
            }
        }
        _ => rpc_err(id, -32601, "Method not found"),
    }
}

async fn call_tool(
    state: &AppState,
    prefs: &tm_db::extensions::FeaturePrefs,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let require_car_id = || -> Result<i16, String> {
        args.get("car_id")
            .and_then(Value::as_i64)
            .and_then(|v| i16::try_from(v).ok())
            .filter(|&id| id > 0)
            .ok_or_else(|| "missing or invalid car_id".to_owned())
    };

    match name {
        "list_vehicles" => {
            let cars = list_cars_with_settings(&state.analytics_pool)
                .await
                .map_err(|e| e.to_string())?;
            let items: Vec<Value> = cars
                .into_iter()
                .map(|c| {
                    json!({
                        "car_id": c.car.id,
                        "name": c.car.name,
                        "model": c.car.model,
                        "trim_badging": c.car.trim_badging,
                        "enabled": c.settings.enabled,
                        "lfp_battery": c.settings.lfp_battery,
                    })
                })
                .collect();
            Ok(json!({ "vehicles": items }))
        }
        "get_vehicle_status" => {
            let car_id = require_car_id()?;
            let map = state.summaries.read().await;
            let sum = map
                .get(&car_id)
                .cloned()
                .ok_or_else(|| format!("vehicle {car_id} not found"))?;
            Ok(serde_json::to_value(sum).map_err(|e| e.to_string())?)
        }
        "list_drives" => {
            let car_id = require_car_id()?;
            let days = args.get("days").and_then(Value::as_i64).unwrap_or(30).clamp(1, 365);
            let limit = clamp_limit(args.get("limit").and_then(Value::as_u64), 20);
            let settings = get_global_settings(&state.analytics_pool).await.map_err(|e| e.to_string())?;
            let to = Utc::now().naive_utc();
            let from = to - chrono::Duration::days(days);
            let rows = list_drives(
                &state.analytics_pool,
                &DrivesFilter {
                    car_id,
                    from,
                    to,
                    length_unit: settings.unit_of_length,
                    temperature_unit: settings.unit_of_temperature,
                    preferred_range: settings.preferred_range,
                    min_distance: rust_decimal::Decimal::ZERO,
                    min_speed: rust_decimal::Decimal::ZERO,
                    geofence_ids: None,
                    location: None,
                    efficiency_mode: "gross".to_owned(),
                    sort_by: None,
                    sort_dir: Some("DESC".to_owned()),
                    include_reduced_range: true,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
            let mut rows = if let Some((gap, km)) = prefs.repark_params() {
                collapse_repark_drive_rows(rows, gap, km, settings.unit_of_length)
            } else {
                rows
            };
            rows.truncate(limit);
            Ok(json!({
                "unit_of_length": settings.unit_of_length,
                "drives": rows
            }))
        }
        "list_charges" => {
            let car_id = require_car_id()?;
            let days = args.get("days").and_then(Value::as_i64).unwrap_or(30).clamp(1, 365);
            let limit = clamp_limit(args.get("limit").and_then(Value::as_u64), 20);
            let to = Utc::now().naive_utc();
            let from = to - chrono::Duration::days(days);
            let mut rows = list_charges(&state.analytics_pool, car_id, from, to)
                .await
                .map_err(|e| e.to_string())?;
            rows.truncate(limit);
            Ok(json!({ "charges": rows }))
        }
        "get_battery_health" => {
            let car_id = require_car_id()?;
            let mut rep = get_battery_health_v2(&state.analytics_pool, car_id)
                .await
                .map_err(|e| e.to_string())?;
            // Keep response compact for LLM context windows
            if rep.points.len() > 24 {
                rep.points = rep.points[rep.points.len() - 24..].to_vec();
            }
            Ok(serde_json::to_value(rep).map_err(|e| e.to_string())?)
        }
        "get_monthly_report" => {
            let car_id = require_car_id()?;
            let tz = (args.get("tz_offset").and_then(Value::as_i64).unwrap_or(0).clamp(-840, 840)) as i32;
            let now_local = (Utc::now().naive_utc() + chrono::Duration::minutes(i64::from(tz))).date();
            let month = args
                .get("month")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| now_local.format("%Y-%m").to_string());
            let rep = get_monthly_report_ext(
                &state.analytics_pool,
                car_id,
                &month,
                tz,
                prefs.repark_params(),
                prefs.places_custom_enabled,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(rep).map_err(|e| e.to_string())?)
        }
        "get_year_in_review" => {
            let car_id = require_car_id()?;
            let year = args.get("year").and_then(Value::as_i64).map(|y| y as i32);
            let tz = (args.get("tz_offset").and_then(Value::as_i64).unwrap_or(0).clamp(-840, 840)) as i32;
            let rep = get_year_review(
                &state.analytics_pool,
                car_id,
                year,
                tz,
                prefs.repark_params(),
                prefs.places_custom_enabled,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(rep).map_err(|e| e.to_string())?)
        }
        "get_frequent_places" => {
            let car_id = require_car_id()?;
            let days = args.get("days").and_then(Value::as_i64).unwrap_or(90).clamp(1, 365);
            let limit = clamp_limit(args.get("limit").and_then(Value::as_u64), 20);
            let since = Utc::now().naive_utc() - chrono::Duration::days(days);
            let places = get_frequent_places_ext(
                &state.analytics_pool,
                car_id,
                Some(since),
                None,
                limit as i64,
                prefs.repark_params(),
                prefs.places_custom_enabled,
                false,
            )
            .await
            .map_err(|e| e.to_string())?;
            Ok(json!({ "places": places }))
        }
        _ => Err(format!("unknown tool: {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_vin_and_coordinates() {
        let raw = json!({
            "car_id": 1,
            "name": "Model Y",
            "vin": "LRWYGCEK000000001",
            "latitude": 24.48,
            "longitude": 118.09,
            "nested": [{ "start_lat": 1.0, "end_lon": 2.0, "distance": 12.5 }]
        });
        let safe = sanitize_mcp_value(raw);
        let s = serde_json::to_string(&safe).unwrap();
        assert!(!s.contains("vin"));
        assert!(!s.contains("latitude"));
        assert!(!s.contains("longitude"));
        assert!(!s.contains("start_lat"));
        assert!(!s.contains("end_lon"));
        assert!(s.contains("Model Y"));
        assert!(s.contains("12.5"));
    }

    #[test]
    fn clamp_limit_enforces_cap_50() {
        assert_eq!(clamp_limit(None, 20), 20);
        assert_eq!(clamp_limit(Some(0), 20), 1);
        assert_eq!(clamp_limit(Some(500), 20), 50);
        assert_eq!(clamp_limit(Some(15), 20), 15);
    }

    #[test]
    fn tool_definitions_are_read_only_and_valid() {
        let defs = tool_definitions();
        let arr = defs["tools"].as_array().unwrap();
        assert_eq!(arr.len(), 8);
        for t in arr {
            assert!(t["name"].is_string());
            assert!(t["inputSchema"].is_object());
        }
    }
}
