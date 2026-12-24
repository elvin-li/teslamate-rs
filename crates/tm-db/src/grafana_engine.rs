use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use futures_util::TryStreamExt;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{Column, PgConnection, PgPool, Row, TypeInfo, ValueRef};
use tokio::sync::Semaphore;

use crate::error::Result;
use crate::queries::get_global_settings;
use crate::types::{LengthUnit, PreferredRange, PressureUnit, TemperatureUnit};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrafanaVariableOption {
    pub value: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrafanaTemplateVar {
    pub name: String,
    pub label: Option<String>,
    pub kind: String,
    pub hide: i64,
    pub multi: bool,
    pub include_all: bool,
    pub all_value: Option<String>,
    pub current: Option<String>,
    pub options: Vec<GrafanaVariableOption>,
    #[serde(default, skip_serializing)]
    pub raw_query_sql: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NormalizedTarget {
    pub ref_id: String,
    pub raw_sql: String,
    pub format: Option<String>,
    pub shared_panel_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NormalizedPanel {
    pub id: i64,
    pub panel_type: String,
    pub title: String,
    pub description: Option<String>,
    pub grid_pos: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_from: Option<String>,
    pub options: Value,
    pub field_config: Value,
    pub transformations: Vec<Value>,
    pub datasource_shared: bool,
    pub targets: Vec<NormalizedTarget>,
    pub collapsed: bool,
    pub parent_row_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NormalizedDashboard {
    pub uid: String,
    pub title: String,
    pub folder: String,
    pub tags: Vec<String>,
    pub source: String,
    pub time_from: String,
    pub time_to: String,
    pub templating: Vec<GrafanaTemplateVar>,
    pub panels: Vec<NormalizedPanel>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColumnDef {
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColumnarDataFrame {
    pub ref_id: String,
    pub columns: Vec<ColumnDef>,
    pub cols: Vec<Vec<Value>>,
    pub row_count: usize,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PanelQueryResult {
    pub panel_id: i64,
    pub frames: Vec<ColumnarDataFrame>,
    pub error: Option<String>,
    pub shared_from_panel_id: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct GrafanaQueryRequest {
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    #[serde(default)]
    pub vars: HashMap<String, String>,
    pub tz_offset_mins: Option<i32>,
    pub panel_ids: Option<Vec<i64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrafanaQueryResponse {
    pub uid: String,
    pub from_ms: i64,
    pub to_ms: i64,
    pub resolved_vars: HashMap<String, String>,
    #[serde(default)]
    pub resolved_var_texts: HashMap<String, String>,
    pub panels: HashMap<String, PanelQueryResult>,
    pub elapsed_ms: u64,
    pub cached: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryExecMode {
    Series,
    Geomap,
    TableOrShared,
    StateTimeline,
}

impl QueryExecMode {
    pub fn from_panel(panel_type: &str, is_shared_source: bool) -> Self {
        if panel_type == "state-timeline" {
            Self::StateTimeline
        } else if is_shared_source
            || matches!(
                panel_type,
                "table" | "piechart" | "barchart" | "histogram" | "bargauge" | "stat" | "gauge" | "candlestick" | "heatmap"
            )
        {
            Self::TableOrShared
        } else if panel_type == "geomap" {
            Self::Geomap
        } else {
            Self::Series
        }
    }
}

pub fn normalize_dashboard(raw: &Value, folder: &str, source: &str) -> std::result::Result<NormalizedDashboard, String> {
    let uid = raw
        .get("uid")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Grafana JSON missing 'uid'".to_owned())?
        .to_owned();
    let title = raw
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(&uid)
        .to_owned();
    let tags = raw
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let time_from = raw
        .pointer("/time/from")
        .and_then(|v| v.as_str())
        .unwrap_or("now-90d")
        .to_owned();
    let time_to = raw
        .pointer("/time/to")
        .and_then(|v| v.as_str())
        .unwrap_or("now")
        .to_owned();

    let templating = raw
        .pointer("/templating/list")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_owned();
                    let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("custom").to_owned();
                    let hide = item.get("hide").and_then(|v| v.as_i64()).unwrap_or(0);
                    let multi = item.get("multi").and_then(|v| v.as_bool()).unwrap_or(false);
                    let include_all = item.get("includeAll").and_then(|v| v.as_bool()).unwrap_or(false);
                    let all_value = item.get("allValue").and_then(|v| v.as_str()).map(ToOwned::to_owned);
                    let q_str = item
                        .get("query")
                        .and_then(|q| {
                            q.as_str()
                                .or_else(|| q.get("rawSql").and_then(|r| r.as_str()))
                                .or_else(|| q.get("query").and_then(|r| r.as_str()))
                        })
                        .unwrap_or("");
                    let mut options: Vec<GrafanaVariableOption> = item
                        .get("options")
                        .and_then(|v| v.as_array())
                        .map(|opts| {
                            opts.iter()
                                .filter_map(|o| {
                                    let val = o.get("value").and_then(val_to_var_string)?;
                                    let txt = o.get("text").and_then(|v| v.as_str()).unwrap_or(&val).to_owned();
                                    Some(GrafanaVariableOption { value: val, text: txt })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if options.is_empty() && kind == "custom" && !q_str.is_empty() {
                        options = parse_custom_options(q_str);
                    }
                    let current = match kind.as_str() {
                        "custom" => item
                            .pointer("/current/value")
                            .and_then(val_to_var_string)
                            .or_else(|| {
                                if include_all {
                                    all_value.clone().or_else(|| Some("$__all".to_owned()))
                                } else {
                                    options.first().map(|o| o.value.clone())
                                }
                            }),
                        "query" => item
                            .pointer("/current/value")
                            .and_then(val_to_var_string)
                            .or_else(|| all_value.clone()),
                        _ => item
                            .pointer("/current/value")
                            .and_then(val_to_var_string)
                            .or_else(|| item.get("query").and_then(val_to_var_string)),
                    };
                    Some(GrafanaTemplateVar {
                        name,
                        label: item.get("label").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(ToOwned::to_owned),
                        kind,
                        hide,
                        multi,
                        include_all,
                        all_value,
                        current,
                        options,
                        raw_query_sql: (!q_str.is_empty()).then(|| q_str.to_owned()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut out_panels = Vec::new();
    let mut missing_gps: Vec<usize> = Vec::new();
    if let Some(panels) = raw.get("panels").and_then(|v| v.as_array()) {
        for p in panels {
            let p_type = p.get("type").and_then(|v| v.as_str()).unwrap_or("unknown");
            let p_id = p.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let collapsed = p.get("collapsed").and_then(|v| v.as_bool()).unwrap_or(false);
            let has_gp = p.get("gridPos").is_some_and(|v| v.is_object());
            let idx = out_panels.len();
            out_panels.push(extract_panel(p, collapsed, None));
            if !has_gp && p_type != "row" {
                missing_gps.push(idx);
            }
            if p_type == "row"
                && let Some(children) = p.get("panels").and_then(|v| v.as_array())
            {
                for c in children {
                    let c_type = c.get("type").and_then(|v| v.as_str()).unwrap_or("unknown");
                    let c_has_gp = c.get("gridPos").is_some_and(|v| v.is_object());
                    let c_idx = out_panels.len();
                    out_panels.push(extract_panel(c, collapsed, Some(p_id)));
                    if !c_has_gp && c_type != "row" {
                        missing_gps.push(c_idx);
                    }
                }
            }
        }
    }

    for idx in missing_gps {
        let inferred = infer_missing_grid_pos(&out_panels, idx);
        out_panels[idx].grid_pos = inferred;
    }

    Ok(NormalizedDashboard {
        uid,
        title,
        folder: folder.to_owned(),
        tags,
        source: source.to_owned(),
        time_from,
        time_to,
        templating,
        panels: out_panels,
    })
}

fn parse_custom_options(query: &str) -> Vec<GrafanaVariableOption> {
    query
        .split(',')
        .filter_map(|entry| {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Some((left, right)) = trimmed.split_once(':') {
                let text = left.trim().to_owned();
                let value = right.trim().to_owned();
                if !value.is_empty() {
                    return Some(GrafanaVariableOption { value, text });
                }
            }
            Some(GrafanaVariableOption {
                value: trimmed.to_owned(),
                text: trimmed.to_owned(),
            })
        })
        .collect()
}

fn val_to_var_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(arr) => {
            let parts: Vec<String> = arr.iter().filter_map(val_to_var_string).collect();
            if parts.is_empty() { None } else { Some(parts.join("|")) }
        }
        _ => None,
    }
}

fn extract_panel(p: &Value, collapsed: bool, parent_row_id: Option<i64>) -> NormalizedPanel {
    let id = p.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
    let panel_type = p.get("type").and_then(|v| v.as_str()).unwrap_or("unknown").to_owned();
    let title = p.get("title").and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let description = p.get("description").and_then(|v| v.as_str()).map(ToOwned::to_owned);
    let grid_pos = p
        .get("gridPos")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| serde_json::json!({ "x": 0, "y": 0, "w": 24, "h": 6 }));
    let time_from = p
        .get("timeFrom")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let options = p.get("options").cloned().unwrap_or(Value::Object(Map::new()));
    let field_config = p.get("fieldConfig").cloned().unwrap_or(Value::Object(Map::new()));
    let transformations = p
        .get("transformations")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let ds_uid = p
        .get("datasource")
        .and_then(|d| d.as_str().or_else(|| d.get("uid").and_then(|u| u.as_str())))
        .unwrap_or("");
    let datasource_shared = ds_uid == "-- Dashboard --";
    let targets = p
        .get("targets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(idx, t)| NormalizedTarget {
                    ref_id: t
                        .get("refId")
                        .and_then(|v| v.as_str())
                        .unwrap_or(match idx {
                            0 => "A",
                            1 => "B",
                            _ => "C",
                        })
                        .to_owned(),
                    raw_sql: t.get("rawSql").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                    format: t.get("format").and_then(|v| v.as_str()).map(ToOwned::to_owned),
                    shared_panel_id: t.get("panelId").and_then(|v| v.as_i64()),
                })
                .collect()
        })
        .unwrap_or_default();

    NormalizedPanel {
        id,
        panel_type,
        title,
        description,
        grid_pos,
        time_from,
        options,
        field_config,
        transformations,
        datasource_shared,
        targets,
        collapsed,
        parent_row_id,
    }
}

/// Infer an appropriate gridPos when an upstream panel omits `gridPos` (e.g. locations.json P12).
fn infer_missing_grid_pos(panels: &[NormalizedPanel], missing_idx: usize) -> Value {
    let mut occupied_y0 = [false; 24];
    let mut row0_heights = Vec::new();
    let mut max_bottom = 0i64;
    for (i, p) in panels.iter().enumerate() {
        if i == missing_idx || p.panel_type == "row" {
            continue;
        }
        let x = p.grid_pos.get("x").and_then(|v| v.as_i64()).unwrap_or(0).clamp(0, 23);
        let y = p.grid_pos.get("y").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        let w = p.grid_pos.get("w").and_then(|v| v.as_i64()).unwrap_or(24).clamp(1, 24);
        let h = p.grid_pos.get("h").and_then(|v| v.as_i64()).unwrap_or(6).max(1);
        max_bottom = max_bottom.max(y + h);
        if y == 0 {
            row0_heights.push(h);
            for slot in occupied_y0.iter_mut().skip(x as usize).take(w as usize) {
                *slot = true;
            }
        }
    }
    if let Some(start_x) = occupied_y0.iter().position(|&used| !used) {
        let mut span = 0usize;
        while start_x + span < 24 && !occupied_y0[start_x + span] {
            span += 1;
        }
        if span >= 2 {
            let h = row0_heights.into_iter().min().unwrap_or(3).clamp(2, 6);
            return serde_json::json!({ "x": start_x, "y": 0, "w": span, "h": h });
        }
    }
    let fallback_h = if panels.get(missing_idx).is_some_and(|p| p.panel_type == "stat") {
        3
    } else {
        6
    };
    serde_json::json!({ "x": 0, "y": max_bottom, "w": 24, "h": fallback_h })
}

/// Verify SQL is strictly a single read-only SELECT/WITH/SHOW statement with no restricted
/// tables/functions, comment smuggling, or dollar-quote escapes.
pub fn validate_read_only_sql(sql: &str) -> std::result::Result<(), String> {
    crate::grafana_security::validate_read_only_sql(sql)
}

fn quote_sql_literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn sanitize_pg_interval(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('\'');
    if trimmed.is_empty() {
        return "'1 hour'".to_owned();
    }
    // Map Grafana shorthands ("5s", "1m", "15m", "1h", "1d", "7d") -> valid PG intervals
    if let Some((num, unit)) = split_compact_interval(trimmed) {
        return format!("'{num} {unit}'");
    }
    if trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-')
    {
        return format!("'{trimmed}'");
    }
    "'1 hour'".to_owned()
}

fn split_compact_interval(s: &str) -> Option<(u64, &'static str)> {
    let s = s.trim();
    if !s.is_ascii() || s.len() < 2 {
        return None;
    }
    let (digits, suffix) = s.split_at(s.len() - 1);
    let num: u64 = digits.parse().ok()?;
    let unit = match suffix {
        "s" => "seconds",
        "m" => "minutes",
        "h" => "hours",
        "d" => "days",
        "w" => "weeks",
        "M" => "months",
        "y" => "years",
        _ => return None,
    };
    Some((num.max(1), unit))
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut i = open_idx;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if !in_single {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn split_top_level_args(inner: &str) -> Vec<&str> {
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            if in_single && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_single = !in_single;
        } else if !in_single {
            match b {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    out.push(inner[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(inner[start..].trim());
    out
}

pub fn auto_interval_for_span(from_ms: i64, to_ms: i64) -> String {
    let secs = ((to_ms - from_ms) / 1000).max(60);
    if secs <= 6 * 3600 {
        "1 minute".to_owned()
    } else if secs <= 48 * 3600 {
        "5 minutes".to_owned()
    } else if secs <= 14 * 86400 {
        "30 minutes".to_owned()
    } else if secs <= 90 * 86400 {
        "2 hours".to_owned()
    } else if secs <= 365 * 86400 {
        "12 hours".to_owned()
    } else {
        "1 day".to_owned()
    }
}

pub fn format_tz_offset(tz_mins: i32) -> String {
    let clamped = tz_mins.clamp(-720, 840);
    if clamped == 0 {
        return "UTC".to_owned();
    }
    // PostgreSQL `timezone(zone, ts)` and `date_trunc(..., zone)` require POSIX timezone strings
    // where negative offsets are east of Greenwich (`UTC-08:00` == ISO `+08:00`).
    let posix_sign = if clamped > 0 { '-' } else { '+' };
    let abs = clamped.abs();
    format!("UTC{posix_sign}{:02}:{:02}", abs / 60, abs % 60)
}

/// Compile Grafana macros and template variables into pure PostgreSQL SQL.
pub fn compile_grafana_sql(
    raw_sql: &str,
    from_ms: i64,
    to_ms: i64,
    tz_mins: i32,
    vars: &HashMap<String, String>,
    trusted_raw_vars: &HashSet<String>,
) -> String {
    compile_grafana_sql_with_texts(
        raw_sql,
        from_ms,
        to_ms,
        tz_mins,
        vars,
        &HashMap::new(),
        trusted_raw_vars,
    )
}

/// Compile Grafana macros and template variables (with display-text `:text` map) into PostgreSQL SQL.
pub fn compile_grafana_sql_with_texts(
    raw_sql: &str,
    from_ms: i64,
    to_ms: i64,
    tz_mins: i32,
    vars: &HashMap<String, String>,
    var_texts: &HashMap<String, String>,
    trusted_raw_vars: &HashSet<String>,
) -> String {
    let from_dt = DateTime::<Utc>::from_timestamp_millis(from_ms).unwrap_or_else(Utc::now);
    let to_dt = DateTime::<Utc>::from_timestamp_millis(to_ms).unwrap_or_else(Utc::now);
    let from_iso = from_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let to_iso = to_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let from_naive = from_dt.format("%Y-%m-%d %H:%M:%S%.3f").to_string();
    let to_naive = to_dt.format("%Y-%m-%d %H:%M:%S%.3f").to_string();
    let from_sec = (from_ms / 1000).to_string();
    let to_sec = (to_ms / 1000).to_string();
    // Use `TIMESTAMP` (UTC without time zone, paired with `SET LOCAL TimeZone = 'UTC'`) so queries
    // directly match TeslaMate's `timestamp without time zone` indexes as IMMUTABLE predicates.
    let from_ts_sql = format!("TIMESTAMP '{from_naive}'");
    let to_ts_sql = format!("TIMESTAMP '{to_naive}'");
    let interval_str = auto_interval_for_span(from_ms, to_ms);
    let tz_str = format_tz_offset(tz_mins);

    // Step 1: Substitute built-in time/interval tokens first
    let mut s = raw_sql.to_owned();
    s = s
        .replace("${__from:date:seconds}", &from_sec)
        .replace("${__to:date:seconds}", &to_sec)
        .replace("${__from:date:iso}", &quote_sql_literal(&from_iso))
        .replace("${__to:date:iso}", &quote_sql_literal(&to_iso))
        .replace("$__interval", &interval_str)
        .replace("$__timezone", &tz_str)
        .replace("$__unixEpochFrom()", &from_sec)
        .replace("$__unixEpochTo()", &to_sec)
        .replace("$__timeFrom()", &quote_sql_literal(&from_iso))
        .replace("$__timeTo()", &quote_sql_literal(&to_iso))
        .replace("$__from", &from_ms.to_string())
        .replace("$__to", &to_ms.to_string());

    // Step 2: Expand function-style Grafana macros BEFORE user template vars so user inputs
    // cannot inject `$__time*` macros (resolve `$interval` argument from `vars` if present).
    let resolve_macro_interval = |iv_arg: &str| -> String {
        let trimmed = iv_arg.trim();
        if trimmed == "$interval" || trimmed == "${interval}" {
            if let Some(v) = vars.get("interval") {
                return sanitize_pg_interval(&sanitize_var_value("interval", v, false));
            }
            return format!("'{interval_str}'");
        }
        sanitize_pg_interval(trimmed)
    };
    s = expand_macro(&s, "$__timeFilter", |args| {
        let col = args.first().copied().unwrap_or("date");
        format!("({col} >= {from_ts_sql} AND {col} <= {to_ts_sql})")
    });
    s = expand_macro(&s, "$__timeGroupAlias", |args| {
        let col = args.first().copied().unwrap_or("date");
        let iv = args.get(1).copied().unwrap_or("1h");
        let pg_iv = resolve_macro_interval(iv);
        format!("date_bin({pg_iv}::interval, {col}, TIMESTAMP '1970-01-01 00:00:00') AS time")
    });
    s = expand_macro(&s, "$__timeGroup", |args| {
        let col = args.first().copied().unwrap_or("date");
        let iv = args.get(1).copied().unwrap_or("1h");
        let pg_iv = resolve_macro_interval(iv);
        format!("date_bin({pg_iv}::interval, {col}, TIMESTAMP '1970-01-01 00:00:00')")
    });
    s = expand_macro(&s, "$__time", |args| {
        let col = args.first().copied().unwrap_or("date");
        format!("{col} AS time")
    });

    // Step 3: Single-pass template variable substitution (never re-expands substituted values)
    let allows_multi_car = {
        let low = s.to_ascii_lowercase();
        low.contains("in ($car_id)") || low.contains("in (${car_id})")
    };
    let mut prepared: HashMap<String, crate::grafana_security::PreparedVarValues> =
        HashMap::with_capacity(vars.len());
    for (key, val) in vars {
        let raw_val = val.as_str();
        let is_trusted = trusted_raw_vars.contains(key);
        let mut safe_val = sanitize_var_value(key, raw_val, is_trusted);
        if matches!(key.as_str(), "car_id" | "selected_car_id")
            && !allows_multi_car
            && let Some((first_id, _)) = safe_val.split_once(',')
        {
            safe_val = first_id.to_owned();
        }
        let bare_val = if key == "geofence" {
            safe_val.replace('|', ",")
        } else {
            safe_val.clone()
        };
        let text_val = var_texts
            .get(key)
            .map(|t| crate::grafana_security::sanitize_custom_var_fallback(t))
            .unwrap_or_else(|| safe_val.clone());
        prepared.insert(
            key.clone(),
            crate::grafana_security::PreparedVarValues {
                raw_val: raw_val.to_owned(),
                safe_val,
                bare_val,
                text_val,
                sqlstring_val: quote_sql_literal(raw_val),
                is_trusted_raw: is_trusted,
                is_strict_numeric: is_strict_numeric_var_key(key),
            },
        );
    }
    s = crate::grafana_security::substitute_vars_single_pass(&s, &prepared);

    // Step 3: On multi-week/yearly spans (>= 14 days), coarsen 2m/5s buckets to fit row caps
    // while keeping coordinate track queries at fine sub-minute granularity.
    if to_ms.saturating_sub(from_ms) >= 14 * 86_400_000 {
        let sql_lower = s.to_ascii_lowercase();
        let is_geo_query = sql_lower.contains("latitude") && sql_lower.contains("longitude");
        let geo_iv = match to_ms.saturating_sub(from_ms) / 86_400_000 {
            0..=1 => "5 seconds",
            2..=7 => "15 seconds",
            8..=30 => "30 seconds",
            _ => "60 seconds",
        };
        let auto_iv = format!("'{interval_str}'::interval");
        let pos_iv = if is_geo_query {
            format!("'{geo_iv}'::interval")
        } else {
            auto_iv.clone()
        };
        s = s
            .replace("'2 minutes'::interval", &auto_iv)
            .replace("date_bin('2 minutes',", &format!("date_bin('{interval_str}',"))
            .replace("date_bin('5 seconds'::interval,", &format!("date_bin({pos_iv},"));
        if s.contains("date_trunc('minute', date)") {
            s = s.replace(
                "date_trunc('minute', date)",
                &format!("date_bin('{interval_str}'::interval, date, TIMESTAMP '1970-01-01 00:00:00')"),
            );
        }
    }

    s.trim().trim_end_matches(';').to_owned()
}

fn is_strict_numeric_var_key(key: &str) -> bool {
    matches!(
        key,
        "car_id"
            | "selected_car_id"
            | "charging_process_id"
            | "top_n"
            | "min_duration"
            | "min_dist"
            | "min_distance"
            | "min_speed"
            | "bucket_width"
            | "days_moving_average_percentiles"
            | "geofence"
            | "min_duration_min"
            | "include_average_percentiles"
            | "high_precision"
            | "intervals_moving_average_percentiles"
            | "duration"
    )
}

fn is_allowed_pg_stat_var(name: &str) -> bool {
    matches!(
        name,
        "pg_stat_statements_info_last_reset"
            | "pg_stat_statements_count"
            | "pg_stat_statements_top_20_mean"
            | "pg_stat_statements_top_20_total"
    )
}

fn build_exclude_formatted_string(exclude_raw: &str) -> String {
    let parts: Vec<String> = exclude_raw
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| quote_sql_literal(&format!("%{p}%")))
        .collect();
    if parts.is_empty() {
        "(ARRAY[''])".to_owned()
    } else {
        format!("(ARRAY[{}])", parts.join(", "))
    }
}

fn sanitize_var_value(key: &str, raw: &str, is_trusted_raw: bool) -> String {
    if is_trusted_raw {
        return raw.to_owned();
    }
    let t = raw.trim();
    match key {
        "car_id" | "selected_car_id" => {
            let ids: Vec<String> = t
                .split(',')
                .filter_map(|p| p.trim().parse::<i64>().ok())
                .map(|n| n.to_string())
                .collect();
            if ids.is_empty() { "1".to_owned() } else { ids.join(",") }
        }
        "drive_id" => {
            if t.eq_ignore_ascii_case("all") {
                "all".to_owned()
            } else {
                t.parse::<i64>().map(|n| n.to_string()).unwrap_or_else(|_| "1".to_owned())
            }
        }
        "charging_process_id" => {
            t.parse::<i64>().map(|n| n.to_string()).unwrap_or_else(|_| "1".to_owned())
        }
        "top_n" => t.parse::<i64>().map(|n| n.clamp(1, 500).to_string()).unwrap_or_else(|_| "20".to_owned()),
        "min_duration" | "min_dist" | "min_distance" | "min_speed" | "bucket_width"
        | "days_moving_average_percentiles" => t
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| n.to_string())
            .unwrap_or_else(|| "0".to_owned()),
        "cost" => {
            if t.is_empty() {
                String::new()
            } else {
                t.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|n| n.to_string())
                    .unwrap_or_default()
            }
        }
        "length_unit" | "distance_unit" => {
            if t == "mi" { "mi".to_owned() } else { "km".to_owned() }
        }
        "alternative_length_unit" => {
            if t == "ft" { "ft".to_owned() } else { "m".to_owned() }
        }
        "temp_unit" => {
            if t == "F" { "F".to_owned() } else { "C".to_owned() }
        }
        "pressure_unit" => {
            if t == "psi" { "psi".to_owned() } else { "bar".to_owned() }
        }
        "preferred_range" => {
            if t == "rated" { "rated".to_owned() } else { "ideal".to_owned() }
        }
        "efficiency" => {
            if t == "by distance" { "by distance".to_owned() } else { "slope-adjusted".to_owned() }
        }
        "interval" => {
            sanitize_pg_interval(t).trim_matches('\'').to_owned()
        }
        "geofence" => {
            let ids: Vec<String> = t
                .split(['|', ','])
                .filter_map(|p| p.trim().parse::<i32>().ok())
                .map(|n| n.to_string())
                .collect();
            if ids.is_empty() { "-1".to_owned() } else { ids.join("|") }
        }
        "period" => match t {
            "day" | "week" | "month" | "quarter" | "year" | "total" => t.to_owned(),
            _ => "month".to_owned(),
        },
        "min_duration_min"
        | "include_average_percentiles"
        | "high_precision"
        | "intervals_moving_average_percentiles"
        | "duration" => t.parse::<i64>().map(|n| n.to_string()).unwrap_or_else(|_| "0".to_owned()),
        "action_filter" | "charge_type" => {
            // Grafana multi-select string variables belong inside `IN ($var)` or `ARRAY[$var]` -> `'A','B'`
            let joined = t
                .split([',', '|'])
                .map(str::trim)
                .filter(|p| !p.is_empty() && *p != "$__all")
                .map(|p| {
                    let clean = match p.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                        Some(inner) if !inner.contains('\'') => inner,
                        _ => p,
                    };
                    quote_sql_literal(clean)
                })
                .collect::<Vec<_>>()
                .join(",");
            if joined.is_empty() { "''".to_owned() } else { joined }
        }
        "aux" => {
            // `battery-health.json` computes hidden JSON object `$aux` interpolated inside `'$aux'::json`.
            // Validate as a JSON object, re-serialize compactly, and escape single quotes for SQL literals.
            serde_json::from_str::<serde_json::Value>(t)
                .ok()
                .filter(|v| v.is_object())
                .and_then(|v| serde_json::to_string(&v).ok())
                .map(|j| j.replace('\'', "''"))
                .unwrap_or_else(|| "{}".to_owned())
        }
        _ => crate::grafana_security::sanitize_custom_var_fallback(t),
    }
}


fn expand_macro<F: Fn(&[&str]) -> String>(input: &str, name: &str, build: F) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        if input[i..].starts_with(name) {
            let after_name = i + name.len();
            let rest_trimmed = input[after_name..].trim_start();
            let ws = input[after_name..].len() - rest_trimmed.len();
            if rest_trimmed.starts_with('(') {
                let open_idx = after_name + ws;
                if let Some(close_idx) = find_matching_paren(input, open_idx) {
                    let inner = &input[open_idx + 1..close_idx];
                    let args = split_top_level_args(inner);
                    out.push_str(&build(&args));
                    i = close_idx + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Resolve dashboard defaults and execute templating query variables read-only against PG.
pub async fn resolve_dashboard_vars(
    pool: &PgPool,
    dash: &NormalizedDashboard,
    req: &GrafanaQueryRequest,
    from_ms: i64,
    to_ms: i64,
) -> (HashMap<String, String>, HashSet<String>, Vec<GrafanaTemplateVar>) {
    let (vars, _texts, trusted_raw, list, _) =
        resolve_dashboard_vars_full(pool, dash, req, from_ms, to_ms).await;
    (vars, trusted_raw, list)
}

pub async fn resolve_dashboard_vars_full(
    pool: &PgPool,
    dash: &NormalizedDashboard,
    req: &GrafanaQueryRequest,
    from_ms: i64,
    to_ms: i64,
) -> (
    HashMap<String, String>,
    HashMap<String, String>,
    HashSet<String>,
    Vec<GrafanaTemplateVar>,
    Option<String>,
) {
    let settings = get_global_settings(pool).await.ok();
    let tz_mins = req.tz_offset_mins.unwrap_or(0);

    let mut vars = HashMap::new();
    let mut trusted_raw = HashSet::new();

    let (len_u, alt_len_u, temp_u, press_u, pref_range, base_url) = if let Some(s) = &settings {
        let lu = match s.unit_of_length {
            LengthUnit::Mi => ("mi", "ft"),
            LengthUnit::Km => ("km", "m"),
        };
        let tu = match s.unit_of_temperature {
            TemperatureUnit::Fahrenheit => "F",
            TemperatureUnit::Celsius => "C",
        };
        let pu = match s.unit_of_pressure {
            PressureUnit::Psi => "psi",
            PressureUnit::Bar => "bar",
        };
        let pr = match s.preferred_range {
            PreferredRange::Rated => "rated",
            PreferredRange::Ideal => "ideal",
        };
        (lu.0, lu.1, tu, pu, pr, s.base_url.clone().unwrap_or_default())
    } else {
        ("km", "m", "C", "bar", "ideal", String::new())
    };

    vars.insert("length_unit".to_owned(), len_u.to_owned());
    vars.insert("alternative_length_unit".to_owned(), alt_len_u.to_owned());
    vars.insert("distance_unit".to_owned(), len_u.to_owned());
    vars.insert(
        "speed_unit".to_owned(),
        if len_u == "mi" { "mph".to_owned() } else { "km/h".to_owned() },
    );
    vars.insert("temp_unit".to_owned(), temp_u.to_owned());
    vars.insert("pressure_unit".to_owned(), press_u.to_owned());
    vars.insert("preferred_range".to_owned(), pref_range.to_owned());
    vars.insert("base_url".to_owned(), base_url);
    vars.insert("car_id".to_owned(), "1".to_owned());
    vars.insert("selected_car_id".to_owned(), "1".to_owned());

    // Apply car default dynamically if cars exist
    if let Ok(Some((first_car_id,))) = sqlx::query_as::<_, (i16,)>(
        "SELECT c.id FROM public.cars c LEFT JOIN public.car_settings cs ON cs.id = c.settings_id ORDER BY COALESCE(cs.enabled, true) DESC, c.id ASC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    {
        vars.insert("car_id".to_owned(), first_car_id.to_string());
        vars.insert("selected_car_id".to_owned(), first_car_id.to_string());
    }

    // Apply request overrides before resolving dependent query vars, blocking hidden
    // computed (`hide == 2`) overrides other than route/car selection IDs.
    let declared_vars: HashSet<&str> = dash
        .templating
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    let hidden_query_vars: HashSet<&str> = dash
        .templating
        .iter()
        .filter(|t| t.kind == "query" && t.hide == 2)
        .map(|t| t.name.as_str())
        .collect();
    let mut req_keys: HashSet<String> = HashSet::new();
    for (k, v) in &req.vars {
        let is_builtin_selector = matches!(
            k.as_str(),
            "car_id" | "selected_car_id" | "drive_id" | "charging_process_id"
        );
        if !is_builtin_selector && !declared_vars.contains(k.as_str()) {
            continue;
        }
        if hidden_query_vars.contains(k.as_str()) && !is_builtin_selector {
            continue;
        }
        vars.insert(k.clone(), v.clone());
        req_keys.insert(k.clone());
    }
    if let Some(cid) = vars.get("car_id").cloned()
        && !req_keys.contains("selected_car_id")
    {
        vars.insert("selected_car_id".to_owned(), cid);
    }

    struct PendingVar {
        name: String,
        label: Option<String>,
        kind: String,
        hide: i64,
        multi: bool,
        include_all: bool,
        all_value: Option<String>,
        q_sql: String,
        cur_val: Option<String>,
        options: Vec<GrafanaVariableOption>,
    }

    let mut parsed_items: Vec<PendingVar> = Vec::with_capacity(dash.templating.len());
    for item in &dash.templating {
        let name = item.name.as_str();
        let kind = item.kind.clone();
        let hide = item.hide;
        let multi = item.multi;
        let include_all = item.include_all;
        let all_value = item.all_value.clone();
        let q_sql = item.raw_query_sql.clone().unwrap_or_default();
        let cur_val = item.current.clone();
        let options = item.options.clone();

        // Phase A: resolve non-query items first so dependent hidden query items see them
        if kind != "query" {
            let expand_all = |opts: &[GrafanaVariableOption], all_v: &Option<String>| -> Option<String> {
                all_v.clone().or_else(|| {
                    let joined: Vec<&str> = opts.iter().map(|o| o.value.as_str()).collect();
                    if joined.is_empty() { None } else { Some(joined.join(",")) }
                })
            };

            if vars.get(name).is_some_and(|v| v == "$__all")
                && let Some(expanded) = expand_all(&options, &all_value)
            {
                vars.insert(name.to_owned(), expanded);
            }

            if !vars.contains_key(name) {
                let resolved = match cur_val.as_deref() {
                    Some("$__all") => expand_all(&options, &all_value),
                    Some(v) if !v.is_empty() => Some(v.to_owned()),
                    _ if (multi || include_all) && all_value.is_none() => {
                        expand_all(&options, &all_value)
                    }
                    _ => all_value
                        .clone()
                        .or_else(|| options.first().map(|o| o.value.clone()))
                        .or_else(|| (kind == "textbox").then(String::new))
                        .or_else(|| (!q_sql.is_empty() && kind == "constant").then(|| q_sql.clone())),
                };
                if let Some(val) = resolved {
                    vars.insert(name.to_owned(), val);
                }
            }
        }

        parsed_items.push(PendingVar {
            name: name.to_owned(),
            label: item.label.clone(),
            kind,
            hide,
            multi,
            include_all,
            all_value,
            q_sql,
            cur_val,
            options,
        });
    }

    // Phase B: short-circuit hidden settings query vars using GlobalSettings, then run remaining
    // query variables inside a single pooled READ ONLY transaction.
    let mut hidden_var_err: Option<String> = None;
    let has_dynamic_query_vars = parsed_items.iter().any(|pv| {
        pv.kind == "query"
            && !pv.q_sql.is_empty()
            && !matches!(
                pv.name.as_str(),
                "length_unit"
                    | "alternative_length_unit"
                    | "distance_unit"
                    | "temp_unit"
                    | "pressure_unit"
                    | "preferred_range"
                    | "base_url"
                    | "speed_unit"
            )
    });
    if has_dynamic_query_vars
        && let Ok(init_tx) = begin_readonly_tx(pool).await
    {
        let mut tx_opt = Some(init_tx);
        let mut last_errs: HashMap<String, String> = HashMap::new();
        for pass in 0..4 {
            let mut resolved_in_pass = 0usize;
            let mut pending_unresolved = 0usize;
            for pv in &mut parsed_items {
                let Some(ref mut tx) = tx_opt else {
                    break;
                };
                if pv.kind != "query" || pv.q_sql.is_empty() {
                    continue;
                }
                if matches!(
                    pv.name.as_str(),
                    "length_unit"
                        | "alternative_length_unit"
                        | "distance_unit"
                        | "temp_unit"
                        | "pressure_unit"
                        | "preferred_range"
                        | "base_url"
                        | "speed_unit"
                ) {
                    continue;
                }
                if pv.name == "exclude_formatted_string" && dash.source == "builtin" {
                    if pass == 0 {
                        let safe_arr = build_exclude_formatted_string(
                            vars.get("exclude").map(String::as_str).unwrap_or(""),
                        );
                        pv.options = vec![GrafanaVariableOption {
                            value: safe_arr.clone(),
                            text: safe_arr.clone(),
                        }];
                        vars.insert(pv.name.clone(), safe_arr);
                        trusted_raw.insert(pv.name.clone());
                        resolved_in_pass += 1;
                    }
                    continue;
                }
                if pass > 0 && !pv.options.is_empty() {
                    continue;
                }
                if validate_read_only_sql(&pv.q_sql).is_err() {
                    continue;
                }
                let compiled =
                    compile_grafana_sql(&pv.q_sql, from_ms, to_ms, tz_mins, &vars, &trusted_raw);
                if validate_read_only_sql(&compiled).is_ok() {
                    match execute_on_conn(tx, "var", &compiled, QueryExecMode::TableOrShared).await {
                        Ok(df) => {
                            let val_col_idx = df
                                .columns
                                .iter()
                                .position(|c| c.name == "__value")
                                .unwrap_or(0);
                            let text_col_idx = df
                                .columns
                                .iter()
                                .position(|c| c.name == "__text")
                                .unwrap_or(val_col_idx);
                            let mut fetched = Vec::new();
                            if !df.cols.is_empty()
                                && val_col_idx < df.cols.len()
                                && text_col_idx < df.cols.len()
                            {
                                for r in 0..df.row_count {
                                    let v_str = json_val_to_plain_str(&df.cols[val_col_idx][r]);
                                    let t_str = json_val_to_plain_str(&df.cols[text_col_idx][r]);
                                    if !v_str.is_empty()
                                        || is_allowed_pg_stat_var(&pv.name)
                                        || pv.name == "exclude_formatted_string"
                                    {
                                        fetched.push(GrafanaVariableOption {
                                            value: v_str,
                                            text: t_str,
                                        });
                                    }
                                }
                            }
                            if !fetched.is_empty() {
                                pv.options = fetched;
                                last_errs.remove(&pv.name);
                                resolved_in_pass += 1;
                            } else {
                                pending_unresolved += 1;
                            }
                        }
                        Err(e) => {
                            pending_unresolved += 1;
                            last_errs.insert(pv.name.clone(), format!("var '${}' query failed: {e}", pv.name));
                            if let Some(prev_tx) = tx_opt.take() {
                                let _ = prev_tx.rollback().await;
                            }
                            match begin_readonly_tx(pool).await {
                                Ok(new_tx) => tx_opt = Some(new_tx),
                                Err(_) => break,
                            }
                        }
                    }
                }
                if pv.hide == 2
                    && !req_keys.contains(&pv.name)
                    && pv.name != "car_id"
                    && pv.name != "selected_car_id"
                    && let Some(first) = pv.options.first()
                {
                    if is_allowed_pg_stat_var(&pv.name) && dash.source == "builtin" {
                        if validate_read_only_sql(&first.value).is_ok() {
                            vars.insert(pv.name.clone(), first.value.clone());
                            trusted_raw.insert(pv.name.clone());
                        }
                    } else {
                        vars.insert(pv.name.clone(), first.value.clone());
                    }
                } else if pv.hide != 2 && !vars.contains_key(&pv.name) {
                    let def = pv
                        .cur_val
                        .as_deref()
                        .filter(|v| !v.is_empty() && *v != "$__all")
                        .map(str::to_owned)
                        .or_else(|| pv.all_value.clone())
                        .or_else(|| pv.options.first().map(|o| o.value.clone()));
                    if let Some(d) = def {
                        vars.insert(pv.name.clone(), d);
                    }
                }
            }
            if tx_opt.is_none() || pending_unresolved == 0 || (pass > 0 && resolved_in_pass == 0) {
                break;
            }
        }
        for pv in &parsed_items {
            if pv.hide == 2
                && pv.kind == "query"
                && pv.options.is_empty()
                && let Some(err_msg) = last_errs.get(&pv.name)
            {
                hidden_var_err = Some(err_msg.clone());
                break;
            }
        }
        if let Some(tx) = tx_opt {
            let _ = tx.rollback().await;
        }
    }

    let mut var_texts: HashMap<String, String> = HashMap::new();
    let mut resolved_list = Vec::with_capacity(parsed_items.len());
    for pv in parsed_items {
        if pv.kind == "query" {
            let expand_all = |opts: &[GrafanaVariableOption], all_v: &Option<String>| -> Option<String> {
                all_v.clone().or_else(|| {
                    let joined: Vec<&str> = opts.iter().map(|o| o.value.as_str()).collect();
                    if joined.is_empty() { None } else { Some(joined.join(",")) }
                })
            };

            if vars.get(&pv.name).is_some_and(|v| v == "$__all")
                && let Some(expanded) = expand_all(&pv.options, &pv.all_value)
            {
                vars.insert(pv.name.clone(), expanded);
                var_texts.insert(pv.name.clone(), "All".to_owned());
            }

            if !vars.contains_key(&pv.name) {
                let def = match pv.cur_val.as_deref() {
                    Some("$__all") => expand_all(&pv.options, &pv.all_value),
                    Some(v) if !v.is_empty() => Some(v.to_owned()),
                    _ => pv
                        .all_value
                        .clone()
                        .or_else(|| pv.options.first().map(|o| o.value.clone())),
                };
                if let Some(d) = def {
                    vars.insert(pv.name.clone(), d);
                }
            }
        }

        // Auto-scale interval variables (like projected-range's 6h) on long spans unless explicitly chosen
        if pv.kind == "interval"
            && !req_keys.contains(&pv.name)
            && to_ms.saturating_sub(from_ms) >= 14 * 86_400_000
        {
            vars.insert(pv.name.clone(), auto_interval_for_span(from_ms, to_ms));
        }

        if let Some(cur) = vars.get(&pv.name)
            && !var_texts.contains_key(&pv.name)
        {
            if cur == "$__all" || pv.all_value.as_deref() == Some(cur.as_str()) {
                var_texts.insert(pv.name.clone(), "All".to_owned());
            } else {
                let mapped: Vec<String> = cur
                    .split([',', '|'])
                    .map(|part| {
                        let trimmed = part.trim();
                        pv.options
                            .iter()
                            .find(|o| o.value == trimmed)
                            .map(|o| o.text.clone())
                            .unwrap_or_else(|| trimmed.to_owned())
                    })
                    .collect();
                var_texts.insert(pv.name.clone(), mapped.join(", "));
            }
        }

        resolved_list.push(GrafanaTemplateVar {
            name: pv.name.clone(),
            label: pv.label,
            kind: pv.kind,
            hide: pv.hide,
            multi: pv.multi,
            include_all: pv.include_all,
            all_value: pv.all_value,
            current: vars.get(&pv.name).cloned(),
            options: pv.options,
            raw_query_sql: (!pv.q_sql.is_empty()).then_some(pv.q_sql),
        });
    }

    // Fallback defaults ONLY for variables still unresolved after templating.list
    for (k, v) in [
        ("geofence", "-1"),
        ("min_duration", "0"),
        ("min_duration_min", "0"),
        ("min_dist", "0"),
        ("min_distance", "0"),
        ("min_speed", "0"),
        ("text_filter", ""),
        ("location", ""),
        ("cost", ""),
        ("efficiency", "slope-adjusted"),
        ("interval", "1 hour"),
        ("period", "month"),
        ("top_n", "20"),
        ("bucket_width", "7200"),
        ("days_moving_average_percentiles", "30"),
        ("include_average_percentiles", "1"),
        ("action_filter", ""),
        ("aux", ""),
        ("show_cities", "true"),
        ("country_code", ""),
        ("city", ""),
        ("region", ""),
        ("address", ""),
    ] {
        vars.entry(k.to_owned()).or_insert_with(|| v.to_owned());
    }

    (vars, var_texts, trusted_raw, resolved_list, hidden_var_err)
}

fn json_val_to_plain_str(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// Compact columnar vectors in-place by keeping even row indices (`len` halves).
fn compact_cols_half(cols: &mut [Vec<Value>], row_count: &mut usize) {
    let mut new_len = 0usize;
    if let Some(first) = cols.first() {
        new_len = (0..first.len()).step_by(2).len();
    }
    for col in cols.iter_mut() {
        let mut write = 0usize;
        for read in (0..col.len()).step_by(2) {
            col.swap(write, read);
            write += 1;
        }
        col.truncate(write);
    }
    *row_count = new_len;
}

/// Returns strictly ascending row indices preserving first/last rows, `extra_pinned` rows,
/// global/bucket extrema per numeric column, and null-gap boundaries, capped at `target_cap`.
pub(crate) fn select_extrema_indices<F>(
    n: usize,
    num_cols: usize,
    target_cap: usize,
    extra_pinned: &[usize],
    val_at: F,
) -> Vec<usize>
where
    F: Fn(usize, usize) -> Option<f64>,
{
    if n <= target_cap || n <= 2 || target_cap < 2 {
        return (0..n).collect();
    }

    if num_cols == 0 {
        let mut out = Vec::with_capacity(target_cap);
        let step = (n - 1) as f64 / (target_cap - 1) as f64;
        let mut last = usize::MAX;
        for i in 0..(target_cap - 1) {
            let idx = (i as f64 * step).round() as usize;
            if idx < n - 1 && (last == usize::MAX || idx > last) {
                out.push(idx);
                last = idx;
            }
        }
        out.push(n - 1);
        return out;
    }

    let mut keep = vec![false; n];
    let mut pinned = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    pinned[0] = true;
    pinned[n - 1] = true;
    for &idx in extra_pinned {
        if idx < n {
            keep[idx] = true;
            pinned[idx] = true;
        }
    }

    for ci in 0..num_cols {
        let mut g_min = f64::INFINITY;
        let mut g_max = f64::NEG_INFINITY;
        let mut g_min_idx = None;
        let mut g_max_idx = None;
        for r in 0..n {
            if let Some(v) = val_at(ci, r) {
                if v < g_min {
                    g_min = v;
                    g_min_idx = Some(r);
                }
                if v > g_max {
                    g_max = v;
                    g_max_idx = Some(r);
                }
            }
        }
        if let Some(idx) = g_min_idx {
            keep[idx] = true;
            pinned[idx] = true;
        }
        if let Some(idx) = g_max_idx {
            keep[idx] = true;
            pinned[idx] = true;
        }
    }

    let slots_per_bucket = (num_cols * 2 + 1).max(2);
    let bucket_count = ((target_cap - 2) / slots_per_bucket).max(1);

    for b in 0..bucket_count {
        let start = b * n / bucket_count;
        let end = (b + 1) * n / bucket_count;
        if end <= start {
            continue;
        }
        for ci in 0..num_cols {
            let mut min_v = f64::INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            let mut min_idx = None;
            let mut max_idx = None;
            let mut first_valid = None;
            let mut last_valid = None;
            let mut first_null = None;
            let mut last_null = None;

            for r in start..end {
                if let Some(v) = val_at(ci, r) {
                    if first_valid.is_none() {
                        first_valid = Some(r);
                    }
                    last_valid = Some(r);
                    if v < min_v {
                        min_v = v;
                        min_idx = Some(r);
                    }
                    if v > max_v {
                        max_v = v;
                        max_idx = Some(r);
                    }
                } else {
                    if first_null.is_none() {
                        first_null = Some(r);
                    }
                    last_null = Some(r);
                }
            }

            if let Some(idx) = min_idx {
                keep[idx] = true;
            }
            if let Some(idx) = max_idx {
                keep[idx] = true;
            }
            if let (Some(fv), Some(lv), Some(fn_idx), Some(ln_idx)) =
                (first_valid, last_valid, first_null, last_null)
            {
                keep[fv] = true;
                keep[lv] = true;
                keep[fn_idx] = true;
                keep[ln_idx] = true;
            } else if first_valid.is_none() && first_null.is_some() {
                keep[start] = true;
                keep[end - 1] = true;
            }
        }
    }

    let all_chosen: Vec<usize> = (0..n).filter(|&i| keep[i]).collect();
    if all_chosen.len() <= target_cap {
        return all_chosen;
    }

    let mut pinned_list = Vec::new();
    let mut unpinned_list = Vec::new();
    for idx in all_chosen {
        if pinned[idx] {
            pinned_list.push(idx);
        } else {
            unpinned_list.push(idx);
        }
    }
    if pinned_list.len() >= target_cap {
        subsample_indices_keeping_ends(&pinned_list, target_cap)
    } else {
        let budget = target_cap - pinned_list.len();
        let mut merged = pinned_list;
        merged.extend(subsample_indices_keeping_ends(&unpinned_list, budget));
        merged.sort_unstable();
        merged
    }
}

/// Compact time-series columnar vectors in-place to at most `target_cap` rows while preserving
/// first/last rows, global/bucket extrema per numeric column, and null-gap boundaries.
fn compact_series_preserve_extrema(
    cols: &mut [Vec<Value>],
    col_defs: &[ColumnDef],
    row_count: &mut usize,
    target_cap: usize,
) {
    let n = *row_count;
    if n <= target_cap || n <= 2 || target_cap < 2 || cols.is_empty() {
        return;
    }

    let numeric_cols: Vec<usize> = col_defs
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (i < cols.len() && c.kind == "number").then_some(i))
        .collect();

    let chosen = select_extrema_indices(n, numeric_cols.len(), target_cap, &[], |ci, r| {
        cols[numeric_cols[ci]][r].as_f64().filter(|v| v.is_finite())
    });

    let new_len = chosen.len();
    for col in cols.iter_mut() {
        for (write, &read) in chosen.iter().enumerate() {
            if write != read {
                col.swap(write, read);
            }
        }
        col.truncate(new_len);
    }
    *row_count = new_len;
}

fn subsample_indices_keeping_ends(arr: &[usize], target: usize) -> Vec<usize> {
    if target == 0 || arr.is_empty() {
        return Vec::new();
    }
    if arr.len() <= target {
        return arr.to_vec();
    }
    if target == 1 {
        return vec![arr[0]];
    }
    let mut out = Vec::with_capacity(target);
    out.push(arr[0]);
    let inner_target = target - 2;
    if inner_target > 0 {
        let span = arr.len() - 2;
        for i in 0..inner_target {
            let pos = 1 + ((i * 2 + 1) * span) / (inner_target * 2);
            if pos > 0 && pos < arr.len() - 1 && out.last().copied() != Some(arr[pos]) {
                out.push(arr[pos]);
            }
        }
    }
    if out.last().copied() != Some(arr[arr.len() - 1]) {
        out.push(arr[arr.len() - 1]);
    }
    out
}

async fn begin_readonly_tx(
    pool: &PgPool,
) -> std::result::Result<sqlx::Transaction<'static, sqlx::Postgres>, String> {
    let mut tx = pool
        .begin_with("BEGIN TRANSACTION READ ONLY")
        .await
        .map_err(|e| format!("tx begin error: {e}"))?;
    sqlx::query("SET LOCAL TimeZone = 'UTC'")
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("tx timezone error: {e}"))?;
    // Keep window/group sorts in RAM instead of spilling temporary files (`pgsql_tmp`) to SSD
    sqlx::query("SET LOCAL work_mem = '16MB'")
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("tx work_mem error: {e}"))?;
    sqlx::query("SET LOCAL statement_timeout = '15000ms'")
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("tx timeout error: {e}"))?;
    Ok(tx)
}

/// Execute a single read-only SQL statement inside `BEGIN TRANSACTION READ ONLY` via bounded streaming.
pub async fn execute_readonly_query(
    pool: &PgPool,
    ref_id: &str,
    sql: &str,
) -> std::result::Result<ColumnarDataFrame, String> {
    execute_readonly_query_mode(pool, ref_id, sql, QueryExecMode::Series).await
}

pub async fn execute_readonly_query_mode(
    pool: &PgPool,
    ref_id: &str,
    sql: &str,
    mode: QueryExecMode,
) -> std::result::Result<ColumnarDataFrame, String> {
    validate_read_only_sql(sql)?;
    if sql.trim().is_empty() {
        return Ok(ColumnarDataFrame {
            ref_id: ref_id.to_owned(),
            columns: Vec::new(),
            cols: Vec::new(),
            row_count: 0,
            elapsed_ms: 0,
            error: None,
        });
    }
    let mut tx = begin_readonly_tx(pool).await?;
    let res = execute_on_conn(&mut tx, ref_id, sql, mode).await;
    let _ = tx.rollback().await;
    res
}

async fn execute_on_conn(
    conn: &mut PgConnection,
    ref_id: &str,
    sql: &str,
    mode: QueryExecMode,
) -> std::result::Result<ColumnarDataFrame, String> {
    const MAX_SERIES_ROWS: usize = 3_000;
    const MAX_GEOMAP_ROWS: usize = 6_000;
    const MAX_TABLE_ROWS: usize = 15_000;
    const MAX_STATE_ROWS: usize = 50_000;
    const MAX_STREAM_ROWS: usize = 250_000;

    let t0 = Instant::now();
    validate_read_only_sql(sql)?;
    if sql.trim().is_empty() {
        return Ok(ColumnarDataFrame {
            ref_id: ref_id.to_owned(),
            columns: Vec::new(),
            cols: Vec::new(),
            row_count: 0,
            elapsed_ms: 0,
            error: None,
        });
    }

    let mut col_defs: Vec<ColumnDef> = Vec::new();
    let mut cols: Vec<Vec<Value>> = Vec::new();
    let mut row_count = 0usize;
    let mut seen = 0usize;
    let mut stride = 1usize;
    let mut last_row_taken = true;
    let mut last_skipped_row: Option<sqlx::postgres::PgRow> = None;
    let mut query_err: Option<String> = None;

    {
        let mut stream = sqlx::query(sql).persistent(false).fetch(&mut *conn);
        loop {
            match stream.try_next().await {
                Ok(Some(row)) => {
                    if col_defs.is_empty() {
                        col_defs = row
                            .columns()
                            .iter()
                            .map(|col| {
                                let tname = col.type_info().name();
                                let kind = match tname {
                                    "TIMESTAMPTZ" | "TIMESTAMP" => "time",
                                    "INT2" | "INT4" | "INT8" | "FLOAT4" | "FLOAT8" | "NUMERIC" => {
                                        "number"
                                    }
                                    "BOOL" => "boolean",
                                    _ => "string",
                                };
                                ColumnDef {
                                    name: col.name().to_owned(),
                                    kind: kind.to_owned(),
                                }
                            })
                            .collect();
                        cols = (0..col_defs.len())
                            .map(|_| Vec::with_capacity(64))
                            .collect();
                    }

                    seen += 1;
                    match mode {
                        QueryExecMode::TableOrShared => {
                            if row_count < MAX_TABLE_ROWS {
                                for (c_idx, col) in row.columns().iter().enumerate() {
                                    cols[c_idx].push(decode_pg_cell(&row, c_idx, col.type_info().name()));
                                }
                                row_count += 1;
                            } else {
                                drop(row);
                                break;
                            }
                        }
                        QueryExecMode::StateTimeline => {
                            if row_count < MAX_STATE_ROWS {
                                for (c_idx, col) in row.columns().iter().enumerate() {
                                    cols[c_idx].push(decode_pg_cell(&row, c_idx, col.type_info().name()));
                                }
                                row_count += 1;
                            } else {
                                drop(row);
                                break;
                            }
                        }
                        QueryExecMode::Series => {
                            for (c_idx, col) in row.columns().iter().enumerate() {
                                cols[c_idx].push(decode_pg_cell(&row, c_idx, col.type_info().name()));
                            }
                            row_count += 1;
                            if row_count >= MAX_SERIES_ROWS * 2 {
                                compact_series_preserve_extrema(
                                    &mut cols,
                                    &col_defs,
                                    &mut row_count,
                                    MAX_SERIES_ROWS,
                                );
                            }
                            if seen >= MAX_STREAM_ROWS {
                                break;
                            }
                        }
                        QueryExecMode::Geomap => {
                            let take = seen == 1 || (seen - 1).is_multiple_of(stride);
                            if take {
                                if row_count >= MAX_GEOMAP_ROWS {
                                    compact_cols_half(&mut cols, &mut row_count);
                                    stride *= 2;
                                }
                                for (c_idx, col) in row.columns().iter().enumerate() {
                                    cols[c_idx].push(decode_pg_cell(&row, c_idx, col.type_info().name()));
                                }
                                row_count += 1;
                                last_row_taken = true;
                                last_skipped_row = None;
                            } else {
                                // Retain the most recent skipped row without decoding until the stream finishes.
                                last_skipped_row = Some(row);
                                last_row_taken = false;
                            }
                            if seen >= MAX_STREAM_ROWS {
                                break;
                            }
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    query_err = Some(format!("{e}"));
                    break;
                }
            }
        }
    }

    if query_err.is_none() && mode == QueryExecMode::Series && row_count > MAX_SERIES_ROWS {
        compact_series_preserve_extrema(&mut cols, &col_defs, &mut row_count, MAX_SERIES_ROWS);
    }

    if query_err.is_none()
        && mode == QueryExecMode::Geomap
        && !last_row_taken
        && let Some(tail_row) = last_skipped_row
        && !cols.is_empty()
    {
        let tail_vals: Vec<Value> = tail_row
            .columns()
            .iter()
            .enumerate()
            .map(|(c_idx, col)| decode_pg_cell(&tail_row, c_idx, col.type_info().name()))
            .collect();
        if row_count < MAX_GEOMAP_ROWS {
            for (c_idx, val) in tail_vals.into_iter().enumerate() {
                cols[c_idx].push(val);
            }
            row_count += 1;
        } else if row_count > 1 {
            let last_idx = row_count - 1;
            for (c_idx, val) in tail_vals.into_iter().enumerate() {
                if let Some(slot) = cols[c_idx].get_mut(last_idx) {
                    *slot = val;
                }
            }
        }
    }

    if let Some(e) = query_err {
        return Err(e);
    }

    Ok(ColumnarDataFrame {
        ref_id: ref_id.to_owned(),
        columns: col_defs,
        cols,
        row_count,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        error: None,
    })
}

fn decode_pg_cell(row: &sqlx::postgres::PgRow, idx: usize, type_name: &str) -> Value {
    match type_name {
        "BOOL" => match row.try_get::<Option<bool>, _>(idx) {
            Ok(Some(b)) => Value::Bool(b),
            _ => Value::Null,
        },
        "INT2" => match row.try_get::<Option<i16>, _>(idx) {
            Ok(Some(v)) => Value::from(v),
            _ => Value::Null,
        },
        "INT4" => match row.try_get::<Option<i32>, _>(idx) {
            Ok(Some(v)) => Value::from(v),
            _ => Value::Null,
        },
        "INT8" => match row.try_get::<Option<i64>, _>(idx) {
            Ok(Some(v)) => Value::from(v),
            _ => Value::Null,
        },
        "FLOAT4" => match row.try_get::<Option<f32>, _>(idx) {
            Ok(Some(v)) => serde_json::Number::from_f64(v as f64)
                .map(Value::Number)
                .unwrap_or(Value::Null),
            _ => Value::Null,
        },
        "FLOAT8" => match row.try_get::<Option<f64>, _>(idx) {
            Ok(Some(v)) => serde_json::Number::from_f64(v)
                .map(Value::Number)
                .unwrap_or(Value::Null),
            _ => Value::Null,
        },
        "NUMERIC" => match row.try_get::<Option<Decimal>, _>(idx) {
            Ok(Some(d)) => d
                .to_f64()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(d.to_string())),
            _ => Value::Null,
        },
        "TIMESTAMPTZ" => match row.try_get::<Option<DateTime<Utc>>, _>(idx) {
            Ok(Some(dt)) => Value::from(dt.timestamp_millis()),
            _ => Value::Null,
        },
        "TIMESTAMP" => match row.try_get::<Option<NaiveDateTime>, _>(idx) {
            Ok(Some(ndt)) => Value::from(ndt.and_utc().timestamp_millis()),
            _ => Value::Null,
        },
        "DATE" => match row.try_get::<Option<NaiveDate>, _>(idx) {
            Ok(Some(d)) => Value::String(d.to_string()),
            _ => Value::Null,
        },
        "JSON" | "JSONB" => match row.try_get::<Option<Value>, _>(idx) {
            Ok(Some(v)) => v,
            _ => Value::Null,
        },
        _ => {
            if let Ok(opt) = row.try_get::<Option<String>, _>(idx) {
                return opt.map(Value::String).unwrap_or(Value::Null);
            }
            if let Ok(raw) = row.try_get_raw(idx)
                && !raw.is_null()
                && let Ok(s) = raw.as_str()
            {
                return Value::String(s.to_owned());
            }
            if let Ok(opt) = row.try_get::<Option<i64>, _>(idx) {
                return opt.map(Value::from).unwrap_or(Value::Null);
            }
            if let Ok(opt) = row.try_get::<Option<f64>, _>(idx) {
                return opt
                    .and_then(serde_json::Number::from_f64)
                    .map(Value::Number)
                    .unwrap_or(Value::Null);
            }
            Value::Null
        }
    }
}

/// Resolve Grafana relative time strings (`now-90d`, `now-7d`, `now`) to UTC epoch millis.
pub fn resolve_time_bounds(req: &GrafanaQueryRequest, default_from: &str) -> (i64, i64) {
    let now_ms = Utc::now().timestamp_millis();
    let to_ms = req.to_ms.unwrap_or(now_ms);
    let from_ms = req.from_ms.unwrap_or_else(|| parse_relative_time(default_from, to_ms));
    (from_ms, to_ms)
}

fn parse_relative_time(expr: &str, now_ms: i64) -> i64 {
    let e = expr.trim();
    if let Some(suffix) = e.strip_prefix("now-")
        && let Some((n, unit)) = split_compact_interval(suffix)
    {
        let secs = match unit {
            "seconds" => n as i64,
            "minutes" => n as i64 * 60,
            "hours" => n as i64 * 3600,
            "days" => n as i64 * 86400,
            "weeks" => n as i64 * 7 * 86400,
            "months" => n as i64 * 30 * 86400,
            "years" => n as i64 * 365 * 86400,
            _ => 90 * 86400,
        };
        return now_ms - secs * 1000;
    }
    now_ms - 90 * 86400 * 1000
}

fn parse_panel_time_from(tf: &str, to_ms: i64) -> i64 {
    let normalized = if tf.starts_with("now-") {
        tf.to_owned()
    } else {
        format!("now-{}", tf.trim())
    };
    parse_relative_time(&normalized, to_ms)
}

fn optimize_panel_raw_sql<'a>(
    uid: &str,
    panel_id: i64,
    ref_id: &str,
    span_ms: i64,
    raw_sql: &'a str,
) -> std::borrow::Cow<'a, str> {
    if uid == "_7WkNSyWk" && panel_id == 36 && ref_id == "A" {
        return std::borrow::Cow::Borrowed(
            "WITH drivedata AS ( \
                SELECT \
                    (ROUND(CASE WHEN '$length_unit' = 'mi' THEN p.speed::double precision * 0.0621371192 ELSE p.speed::double precision * 0.1 END) * 10)::double precision AS speed_section_${length_unit}, \
                    EXTRACT(EPOCH FROM (LEAD(p.\"date\") OVER (PARTITION BY p.drive_id ORDER BY p.\"date\") - p.\"date\")) AS seconds_elapsed \
                FROM positions p \
                WHERE p.car_id = $car_id AND $__timeFilter(p.date) AND p.ideal_battery_range_km IS NOT NULL AND p.drive_id IS NOT NULL \
            ) \
            SELECT \
                speed_section_${length_unit} AS \"Speed\", \
                SUM(seconds_elapsed) * 100.0 / NULLIF(SUM(SUM(seconds_elapsed)) OVER (), 0) AS \"Elapsed\", \
                TO_CHAR((SUM(seconds_elapsed) || ' second')::interval, 'HH24:MI:SS') AS \"Time\" \
            FROM drivedata \
            WHERE speed_section_${length_unit} > 0 \
            GROUP BY speed_section_${length_unit} \
            ORDER BY speed_section_${length_unit}",
        );
    }
    if uid == "WopVO_mgz" && panel_id == 2 {
        if ref_id == "A" && span_ms >= 14 * 86_400_000 {
            return std::borrow::Cow::Owned(
                raw_sql
                    .replace("timezone('UTC', date)", "date")
                    .replace("to_timestamp(${__from:date:seconds})", "TIMESTAMP '1970-01-01 00:00:00'"),
            );
        }
        if ref_id == "C" && span_ms >= 90 * 86_400_000 {
            return std::borrow::Cow::Owned(
                raw_sql
                    .replace("concat($bucket_width, ' seconds')::INTERVAL", "make_interval(secs => GREATEST($bucket_width::int, 14400))")
                    .replace("86400 / $bucket_width", "86400 / GREATEST($bucket_width::int, 14400)"),
            );
        }
    }
    if uid == "teslamate-temperatures" {
        if panel_id == 5 && !raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
            return std::borrow::Cow::Owned(raw_sql.replace(
                "WHERE car_id = $car_id",
                "WHERE car_id = $car_id\n  AND ideal_battery_range_km IS NOT NULL",
            ));
        }
        if panel_id == 8 && !raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
            return std::borrow::Cow::Owned(raw_sql.replace(
                "WHERE car_id = $car_id AND outside_temp IS NOT NULL",
                "WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND outside_temp IS NOT NULL",
            ));
        }
    }
    if uid == "FkUpJpQZk" {
        if panel_id == 42 {
            let mut sql = if raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
                raw_sql.to_owned()
            } else {
                raw_sql.replace(
                    "AND car_id = $car_id\n",
                    "AND car_id = $car_id AND ideal_battery_range_km IS NOT NULL\n",
                )
            };
            if span_ms >= 14 * 86_400_000 {
                sql = sql.replace("$__timeGroup(date, '5s')", "$__timeGroup(date, $__interval)");
            }
            return std::borrow::Cow::Owned(sql);
        }
        if span_ms >= 14 * 86_400_000 {
            if panel_id == 6 && ref_id == "A" {
                return std::borrow::Cow::Borrowed(if span_ms >= 90 * 86_400_000 {
                    "SELECT time, drive_id, latitude, longitude \
                    FROM ( \
                        SELECT date AS time, \
                               drive_id, \
                               latitude, \
                               longitude, \
                               drive_id IS DISTINCT FROM lag(drive_id) OVER (ORDER BY date ASC) \
                                 OR floor(extract(epoch FROM date) / 180) \
                                      IS DISTINCT FROM floor(extract(epoch FROM lag(date) OVER (ORDER BY date ASC)) / 180) \
                                 AS keep_pt \
                        FROM positions \
                        WHERE car_id = $car_id \
                          AND ideal_battery_range_km IS NOT NULL \
                          AND drive_id IS NOT NULL \
                          AND latitude IS NOT NULL \
                          AND longitude IS NOT NULL \
                          AND $__timeFilter(date) \
                    ) s \
                    WHERE keep_pt \
                    ORDER BY time ASC"
                } else {
                    "SELECT time, drive_id, latitude, longitude \
                    FROM ( \
                        SELECT date AS time, \
                               drive_id, \
                               latitude, \
                               longitude, \
                               drive_id IS DISTINCT FROM lag(drive_id) OVER (ORDER BY date ASC) \
                                 OR floor(extract(epoch FROM date) / 30) \
                                      IS DISTINCT FROM floor(extract(epoch FROM lag(date) OVER (ORDER BY date ASC)) / 30) \
                                 AS keep_pt \
                        FROM positions \
                        WHERE car_id = $car_id \
                          AND ideal_battery_range_km IS NOT NULL \
                          AND drive_id IS NOT NULL \
                          AND latitude IS NOT NULL \
                          AND longitude IS NOT NULL \
                          AND $__timeFilter(date) \
                    ) s \
                    WHERE keep_pt \
                    ORDER BY time ASC"
                });
            }
            if panel_id == 8 && ref_id == "A" {
                return std::borrow::Cow::Borrowed(if span_ms >= 90 * 86_400_000 {
                    "SELECT $__timeGroup(date, '15m') AS time, \
                        ROUND(convert_m(avg(elevation), '$alternative_length_unit')) AS elevation_${alternative_length_unit} \
                    FROM positions \
                    WHERE car_id = $car_id \
                      AND ideal_battery_range_km IS NOT NULL \
                      AND elevation IS NOT NULL \
                      AND $__timeFilter(date) \
                    GROUP BY 1 \
                    ORDER BY 1 ASC"
                } else {
                    "SELECT $__timeGroup(date, '5m') AS time, \
                        ROUND(convert_m(avg(elevation), '$alternative_length_unit')) AS elevation_${alternative_length_unit} \
                    FROM positions \
                    WHERE car_id = $car_id \
                      AND ideal_battery_range_km IS NOT NULL \
                      AND elevation IS NOT NULL \
                      AND $__timeFilter(date) \
                    GROUP BY 1 \
                    ORDER BY 1 ASC"
                });
            }
        }
    }
    if uid == "kOuP_Fggz" {
        if panel_id == 22 {
            return std::borrow::Cow::Owned(
                raw_sql
                    .replace(
                        "FROM positions, charge_dates\n\tWHERE\n\t\tcar_id = $car_id",
                        "FROM positions, charge_dates\n\tWHERE\n\t\tcar_id = $car_id\n\t\tAND ideal_battery_range_km IS NOT NULL",
                    )
                    .replace(
                        "FROM positions\n  WHERE car_id = $car_id",
                        "FROM positions\n  WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL",
                    ),
            );
        }
        if span_ms >= 14 * 86_400_000 {
            if panel_id == 13 && ref_id == "A" {
                return std::borrow::Cow::Borrowed(
                    "SELECT $__timeGroupAlias(date, $__interval, NULL), avg(battery_level) AS \"SOC\" \
                    FROM ( \
                        SELECT battery_level, date FROM positions WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND $__timeFilter(date) \
                        UNION ALL \
                        SELECT battery_level, date FROM charges c JOIN charging_processes p ON p.id = c.charging_process_id WHERE $__timeFilter(date) AND p.car_id = $car_id \
                    ) AS data GROUP BY 1 ORDER BY 1 ASC",
                );
            }
            if panel_id == 15 && ref_id == "B" {
                return std::borrow::Cow::Borrowed(
                    "SELECT $__timeGroupAlias(date, $__interval, NULL), \
                    avg(charger_power) AS charger_power, \
                    max(case when battery_heater_on then 1 when battery_heater then 1 else 0 end) as battery_heater, \
                    avg(CASE WHEN c.fast_charger_present IS NOT TRUE THEN c.charger_actual_current END) AS charger_actual_current, \
                    max(c.charge_energy_added) AS charge_energy_added \
                    FROM charges c JOIN charging_processes p ON p.id = c.charging_process_id \
                    WHERE $__timeFilter(date) AND p.car_id = $car_id GROUP BY 1 ORDER BY 1 ASC",
                );
            }
            if panel_id == 15 && ref_id == "C" {
                return std::borrow::Cow::Borrowed(
                    "SELECT $__timeGroupAlias(date, $__interval, NULL), \
                    avg(CASE WHEN c.fast_charger_present IS NOT TRUE THEN c.charger_voltage END) AS \"AC Input Voltage [V]\" \
                    FROM charges c JOIN charging_processes p ON p.id = c.charging_process_id \
                    WHERE $__timeFilter(date) AND p.car_id = $car_id GROUP BY 1 ORDER BY 1 ASC",
                );
            }
        }
    }
    std::borrow::Cow::Borrowed(raw_sql)
}

fn fnum(v: Option<f64>) -> Value {
    v.and_then(serde_json::Number::from_f64)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn empty_df(ref_id: &str, cols_spec: &[(&str, &str)], elapsed_ms: u64) -> ColumnarDataFrame {
    ColumnarDataFrame {
        ref_id: ref_id.to_owned(),
        columns: cols_spec
            .iter()
            .map(|(n, k)| ColumnDef {
                name: (*n).to_owned(),
                kind: (*k).to_owned(),
            })
            .collect(),
        cols: vec![Vec::new(); cols_spec.len()],
        row_count: 0,
        elapsed_ms,
        error: None,
    }
}

fn push_df_row(df: &mut ColumnarDataFrame, vals: Vec<Value>) {
    for (idx, val) in vals.into_iter().enumerate() {
        if let Some(col) = df.cols.get_mut(idx) {
            col.push(val);
        }
    }
    df.row_count += 1;
}

fn err_panel(panel_id: i64, ref_id: &str, err: String) -> PanelQueryResult {
    PanelQueryResult {
        panel_id,
        frames: vec![ColumnarDataFrame {
            ref_id: ref_id.to_owned(),
            columns: Vec::new(),
            cols: Vec::new(),
            row_count: 0,
            elapsed_ms: 0,
            error: Some(err.clone()),
        }],
        error: Some(err),
        shared_from_panel_id: None,
    }
}

async fn execute_drive_details_all_fast(
    pool: &PgPool,
    from_ms: i64,
    to_ms: i64,
    vars: &HashMap<String, String>,
    filter_set: &Option<HashSet<i64>>,
) -> HashMap<String, PanelQueryResult> {
    let want = |pid: i64| filter_set.as_ref().is_none_or(|fs| fs.contains(&pid));
    let cid: i16 = vars.get("car_id").and_then(|s| s.parse().ok()).unwrap_or(1);
    let len_u = if vars.get("length_unit").is_some_and(|s| s == "mi") { "mi" } else { "km" };
    let spd_u = if len_u == "mi" { "mih" } else { "kmh" };
    let len_factor = if len_u == "mi" { 0.621_371_192 } else { 1.0 };
    let alt_u = if vars.get("alternative_length_unit").is_some_and(|s| s == "ft") { "ft" } else { "m" };
    let alt_factor = if alt_u == "ft" { 3.280_839_895 } else { 1.0 };
    let temp_u = if vars.get("temp_unit").is_some_and(|s| s == "F") { "f" } else { "c" };
    let temp_f = temp_u == "f";
    let conv_t = |c_opt: Option<f64>| c_opt.map(|c| if temp_f { c * 1.8 + 32.0 } else { c });
    let press_u = if vars.get("pressure_unit").is_some_and(|s| s == "psi") { "psi" } else { "bar" };
    let press_factor = if press_u == "psi" { 14.503_773_8 } else { 1.0 };
    let pref_range = if vars.get("preferred_range").is_some_and(|s| s == "rated") { "rated" } else { "ideal" };

    let from_dt = DateTime::<Utc>::from_timestamp_millis(from_ms.min(to_ms))
        .unwrap_or_default()
        .naive_utc();
    let to_dt = DateTime::<Utc>::from_timestamp_millis(from_ms.max(to_ms))
        .unwrap_or_else(Utc::now)
        .naive_utc();

    #[derive(sqlx::FromRow)]
    struct RestSampleRow {
        ts_ms: i64,
        speed: Option<f64>,
        power: Option<f64>,
        rated_battery_range_km: Option<f64>,
        ideal_battery_range_km: Option<f64>,
        est_battery_range_km: Option<f64>,
        battery_level: Option<f64>,
        usable_battery_level: Option<f64>,
        battery_heater: Option<i32>,
        outside_temp: Option<f64>,
        inside_temp: Option<f64>,
        driver_temp_setting: Option<f64>,
        passenger_temp_setting: Option<f64>,
        is_climate_on: Option<i32>,
        fan_status: Option<f64>,
        tpms_pressure_fl: Option<f64>,
        tpms_pressure_fr: Option<f64>,
        tpms_pressure_rl: Option<f64>,
        tpms_pressure_rr: Option<f64>,
    }
    let span_ms = from_ms.max(to_ms).saturating_sub(from_ms.min(to_ms));
    let span_secs = (span_ms / 1000).max(1);
    let step_secs: i64 = (span_secs / 900).max(15);

    let need_summary = want(38) || want(14) || want(34) || want(10) || want(20) || want(12) || want(18) || want(37) || want(35) || want(40);
    let need_rest = want(39) || want(6) || want(32);
    let need_pk_geo = want(4) || want(8);

    // Run Summary (1) + REST B-tree probe (2) concurrently (max 2 pool conns); run Drive PK geo/elev
    // lazily afterwards only if Panel 4/8 requested or REST returned empty (max 2 pool conns).
    let p_sum = pool.clone();
    let sum_handle = tokio::spawn(async move {
        if !need_summary {
            return Ok(None);
        }
        let t0 = Instant::now();
        let mut tx = begin_readonly_tx(&p_sum).await?;
        let range_expr = if pref_range == "rated" {
            "(d.start_rated_range_km - d.end_rated_range_km)"
        } else {
            "(d.start_ideal_range_km - d.end_ideal_range_km)"
        };
        let q = format!(
            "SELECT count(*)::bigint, min(d.start_km)::float8, max(d.end_km)::float8, \
             COALESCE(sum(d.distance), 0)::float8, \
             COALESCE(sum(extract(epoch FROM d.end_date - d.start_date)), 0)::float8, \
             COALESCE(sum({range_expr} * COALESCE(c.efficiency, 0.15)), 0)::float8, \
             COALESCE(sum(d.ascent), 0)::bigint, \
             COALESCE(sum(d.descent), 0)::bigint, \
             COALESCE(sum(GREATEST(COALESCE(d.end_position_id, 0)::bigint - COALESCE(d.start_position_id, 0)::bigint, 0)), 0)::bigint \
             FROM drives d JOIN cars c ON c.id = d.car_id \
             WHERE d.car_id = $1 AND d.end_date IS NOT NULL AND d.start_date >= $2 AND d.start_date <= $3"
        );
        let row = sqlx::query_as::<_, (i64, Option<f64>, Option<f64>, f64, f64, f64, i64, i64, i64)>(&q)
            .bind(cid)
            .bind(from_dt)
            .bind(to_dt)
            .persistent(false)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| format!("{e}"));
        let _ = tx.rollback().await;
        row.map(|r| Some((r, t0.elapsed().as_millis() as u64)))
    });

    let p_rest = pool.clone();
    let rest_handle = tokio::spawn(async move {
        if !need_rest {
            return Ok(None);
        }
        let t0 = Instant::now();
        let mut tx = begin_readonly_tx(&p_rest).await?;
        let q = "WITH buckets AS ( \
                SELECT gs AS b_start, gs + make_interval(secs => $4::double precision) AS b_end \
                FROM generate_series($2::timestamp, $3::timestamp, make_interval(secs => $4::double precision)) gs \
            ) \
            SELECT DISTINCT ON (p.id) \
                (extract(epoch FROM (p.date AT TIME ZONE 'UTC')) * 1000)::bigint AS ts_ms, \
                p.speed::float8 AS speed, p.power::float8 AS power, \
                p.rated_battery_range_km::float8 AS rated_battery_range_km, \
                p.ideal_battery_range_km::float8 AS ideal_battery_range_km, \
                p.est_battery_range_km::float8 AS est_battery_range_km, \
                p.battery_level::float8 AS battery_level, \
                p.usable_battery_level::float8 AS usable_battery_level, \
                p.battery_heater::int AS battery_heater, \
                p.outside_temp::float8 AS outside_temp, p.inside_temp::float8 AS inside_temp, \
                p.driver_temp_setting::float8 AS driver_temp_setting, \
                p.passenger_temp_setting::float8 AS passenger_temp_setting, \
                p.is_climate_on::int AS is_climate_on, p.fan_status::float8 AS fan_status, \
                p.tpms_pressure_fl::float8 AS tpms_pressure_fl, p.tpms_pressure_fr::float8 AS tpms_pressure_fr, \
                p.tpms_pressure_rl::float8 AS tpms_pressure_rl, p.tpms_pressure_rr::float8 AS tpms_pressure_rr \
            FROM buckets b \
            CROSS JOIN LATERAL ( \
                SELECT id, date, speed, power, rated_battery_range_km, ideal_battery_range_km, est_battery_range_km, \
                       battery_level, usable_battery_level, battery_heater, outside_temp, inside_temp, \
                       driver_temp_setting, passenger_temp_setting, is_climate_on, fan_status, \
                       tpms_pressure_fl, tpms_pressure_fr, tpms_pressure_rl, tpms_pressure_rr \
                FROM positions \
                WHERE car_id = $1 AND ideal_battery_range_km IS NOT NULL AND date >= b.b_start AND date < b.b_end \
                ORDER BY date ASC LIMIT 1 \
            ) p ORDER BY p.id ASC";
        let rows = sqlx::query_as::<_, RestSampleRow>(q)
            .bind(cid)
            .bind(from_dt)
            .bind(to_dt)
            .bind(step_secs as f64)
            .persistent(false)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| format!("{e}"));
        let _ = tx.rollback().await;
        rows.map(|r| Some((r, t0.elapsed().as_millis() as u64)))
    });

    let sum_res = sum_handle.await.unwrap_or_else(|e| Err(format!("{e}")));
    let rest_res = rest_handle.await.unwrap_or_else(|e| Err(format!("{e}")));
    let need_geo_fallback = matches!(&rest_res, Ok(Some((rows, _))) if rows.is_empty());

    let geo_res = if need_pk_geo || need_geo_fallback {
        let t0 = Instant::now();
        async {
            let mut tx = begin_readonly_tx(pool).await?;
            let (min_probes, probe_budget, max_per_drive): (i32, f64, i32) = if span_secs >= 30 * 86400 {
                (0, 1800.0, 35)
            } else {
                (1, 3600.0, 59)
            };
            let q = "WITH d_win AS ( \
                    SELECT id, start_position_id, end_position_id, \
                           GREATEST(EXTRACT(EPOCH FROM (end_date - start_date)), 1.0) AS dur, \
                           SUM(GREATEST(EXTRACT(EPOCH FROM (end_date - start_date)), 1.0)) OVER () AS total_dur, \
                           COUNT(*) OVER () AS total_cnt \
                    FROM drives \
                    WHERE car_id = $1 AND end_date IS NOT NULL \
                      AND start_position_id IS NOT NULL AND end_position_id IS NOT NULL \
                      AND start_date >= $2 AND start_date <= $3 \
                ), pts AS ( \
                    SELECT d.id AS d_id, d.end_position_id, \
                           LEAST(d.end_position_id::bigint, GREATEST(d.start_position_id::bigint, \
                               CASE WHEN n_max = 0 THEN (d.start_position_id::bigint + d.end_position_id::bigint) / 2 \
                                    ELSE d.start_position_id::bigint + ((d.end_position_id::bigint - d.start_position_id::bigint) * gs.i / n_max) END \
                           ))::int AS tid \
                    FROM d_win d \
                    CROSS JOIN LATERAL ( \
                        SELECT GREATEST(CASE WHEN d.total_cnt > 400 THEN $4 ELSE 1 END, LEAST($5, CEIL($6 * d.dur / NULLIF(d.total_dur, 0))::int)) AS n_max \
                    ) cnt \
                    CROSS JOIN LATERAL generate_series(0, cnt.n_max) AS gs(i) \
                ) \
                SELECT DISTINCT ON (p.id) \
                    (extract(epoch FROM (p.date AT TIME ZONE 'UTC')) * 1000)::bigint, \
                    pts.d_id, p.latitude::float8, p.longitude::float8, p.elevation::float8, p.speed::float8, p.power::float8 \
                FROM pts \
                CROSS JOIN LATERAL ( \
                    SELECT id, date, latitude, longitude, elevation, speed, power \
                    FROM positions \
                    WHERE id >= pts.tid AND id <= pts.end_position_id AND drive_id = pts.d_id \
                    ORDER BY id ASC LIMIT 1 \
                ) p ORDER BY p.id ASC";
            let rows = sqlx::query_as::<_, (i64, i32, f64, f64, Option<f64>, Option<f64>, Option<f64>)>(q)
                .bind(cid)
                .bind(from_dt)
                .bind(to_dt)
                .bind(min_probes)
                .bind(max_per_drive)
                .bind(probe_budget)
                .persistent(false)
                .fetch_all(&mut *tx)
                .await
                .map_err(|e| format!("{e}"));
            let _ = tx.rollback().await;
            rows.map(|r| Some((r, t0.elapsed().as_millis() as u64)))
        }
        .await
    } else {
        Ok(None)
    };

    let mut out: HashMap<String, PanelQueryResult> = HashMap::new();
    let mut est_pos_span: i64 = 0;
    let mut sum_dur_s: f64 = 0.0;

    match sum_res {
        Ok(Some(((cnt, min_km, max_km, sum_dist, dur_s, net_kwh, ascent, descent, span), ms))) => {
            est_pos_span = span;
            sum_dur_s = dur_s;
            let dist_u = sum_dist * len_factor;
            if want(38) {
                let mut df = empty_df("A", &[("Odometer", "string")], ms);
                let txt = if cnt > 0 {
                    match (min_km, max_km) {
                        (Some(a), Some(b)) => format!("{} - {} {len_u}", (a * len_factor).round() as i64, (b * len_factor).round() as i64),
                        (Some(a), None) => format!("{} {len_u}", (a * len_factor).round() as i64),
                        (None, Some(b)) => format!("{} {len_u}", (b * len_factor).round() as i64),
                        _ => format!(" {len_u}"),
                    }
                } else {
                    format!(" {len_u}")
                };
                push_df_row(&mut df, vec![Value::String(txt)]);
                out.insert("38".to_owned(), PanelQueryResult { panel_id: 38, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(14) {
                let mut df = empty_df("A", &[("sec_diff", "number")], ms);
                push_df_row(&mut df, vec![fnum(Some(dur_s))]);
                out.insert("14".to_owned(), PanelQueryResult { panel_id: 14, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(34) {
                let mut df = empty_df("A", &[("?column?", "number")], ms);
                push_df_row(&mut df, vec![Value::from(span_secs)]);
                out.insert("34".to_owned(), PanelQueryResult { panel_id: 34, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(10) {
                let mut df = empty_df("A", &[(len_u, "number")], ms);
                push_df_row(&mut df, vec![if cnt > 0 { fnum(Some(dist_u)) } else { Value::Null }]);
                out.insert("10".to_owned(), PanelQueryResult { panel_id: 10, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(20) {
                let mut df_a = empty_df("A", &[("UP", "string")], ms);
                let mut df_b = empty_df("B", &[("DOWN", "string")], ms);
                let up_v = (ascent as f64 * alt_factor).round() as i64;
                let dn_v = (descent as f64 * alt_factor).round() as i64;
                push_df_row(&mut df_a, vec![Value::String(format!("{up_v} {alt_u}"))]);
                push_df_row(&mut df_b, vec![Value::String(format!("-{dn_v} {alt_u}"))]);
                out.insert("20".to_owned(), PanelQueryResult { panel_id: 20, frames: vec![df_a, df_b], error: None, shared_from_panel_id: None });
            }
            if want(12) {
                let mut df = empty_df("A", &[("sum", "number")], ms);
                push_df_row(&mut df, vec![if cnt > 0 { fnum(Some(net_kwh)) } else { Value::Null }]);
                out.insert("12".to_owned(), PanelQueryResult { panel_id: 12, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(18) {
                let mut df = empty_df("A", &[(len_u, "number")], ms);
                let cons = if cnt > 0 && dist_u > 0.001 { Some(net_kwh * 1000.0 / dist_u) } else { None };
                push_df_row(&mut df, vec![fnum(cons)]);
                out.insert("18".to_owned(), PanelQueryResult { panel_id: 18, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(37) {
                let col_n = format!("speed_{spd_u}");
                let mut df = empty_df("A", &[(&col_n, "number")], ms);
                let avg_spd = if cnt > 0 && dur_s > 0.5 { Some(dist_u / (dur_s / 3600.0)) } else { None };
                push_df_row(&mut df, vec![fnum(avg_spd)]);
                out.insert("37".to_owned(), PanelQueryResult { panel_id: 37, frames: vec![df], error: None, shared_from_panel_id: None });
            }
        }
        Err(e) => {
            for pid in [38, 14, 34, 10, 20, 12, 18, 37] {
                if want(pid) {
                    out.insert(pid.to_string(), err_panel(pid, "A", e.clone()));
                }
            }
        }
        Ok(None) => {}
    }

    // Query 4: Speed Histogram (P35) + Energy Recovered (P40)
    if want(35) || want(40) {
        let p4 = pool.clone();
        if est_pos_span > 350_000 {
            let t0 = Instant::now();
            let q = "WITH d_win AS ( \
                    SELECT id, start_position_id, end_position_id, \
                           GREATEST(EXTRACT(EPOCH FROM (end_date - start_date)), 1.0) AS dur, \
                           SUM(GREATEST(EXTRACT(EPOCH FROM (end_date - start_date)), 1.0)) OVER () AS total_dur \
                    FROM drives \
                    WHERE car_id = $1 AND end_date IS NOT NULL AND start_position_id IS NOT NULL AND end_position_id IS NOT NULL \
                      AND start_date >= $2 AND start_date <= $3 \
                ), pts AS ( \
                    SELECT d.id AS d_id, d.end_position_id, \
                           LEAST(d.end_position_id::bigint, GREATEST(d.start_position_id::bigint, \
                               d.start_position_id::bigint + FLOOR((d.end_position_id::bigint - d.start_position_id::bigint)::double precision * (gs.i + 0.5) / GREATEST(1, LEAST(80, CEIL(4200.0 * d.dur / NULLIF(d.total_dur, 0))::int)))::bigint \
                           ))::int AS tid, \
                           (d.dur / GREATEST(1, LEAST(80, CEIL(4200.0 * d.dur / NULLIF(d.total_dur, 0))::int)))::float8 AS weight_s \
                    FROM d_win d \
                    CROSS JOIN LATERAL generate_series(0, GREATEST(1, LEAST(80, CEIL(4200.0 * d.dur / NULLIF(d.total_dur, 0))::int)) - 1) AS gs(i) \
                ) SELECT p.speed::float8, p.power::float8, pts.weight_s \
                FROM pts CROSS JOIN LATERAL ( \
                    SELECT speed, power FROM positions \
                    WHERE id >= pts.tid AND id <= pts.end_position_id AND drive_id = pts.d_id \
                    ORDER BY id ASC LIMIT 1 \
                ) p";
            let res = async {
                let mut tx = begin_readonly_tx(&p4).await?;
                let r = sqlx::query_as::<_, (Option<f64>, Option<f64>, f64)>(q)
                    .bind(cid)
                    .bind(from_dt)
                    .bind(to_dt)
                    .persistent(false)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(|e| format!("{e}"));
                let _ = tx.rollback().await;
                r
            }
            .await;
            let ms = t0.elapsed().as_millis() as u64;
            match res {
                Ok(samples) => {
                    let mut speed_weights: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
                    let mut total_spd_w = 0.0f64;
                    let mut regen_kwh = 0.0f64;
                    for (spd_opt, pwr_opt, w_s) in samples {
                        if let Some(spd) = spd_opt {
                            let bucket = (((spd * len_factor) / 10.0).round() as i64) * 10;
                            if bucket > 0 {
                                *speed_weights.entry(bucket).or_insert(0.0) += w_s;
                                total_spd_w += w_s;
                            }
                        }
                        if let Some(pwr) = pwr_opt
                            && pwr < 0.0
                        {
                            regen_kwh += (-pwr) * (w_s / 3600.0);
                        }
                    }
                    if want(35) {
                        let mut df = empty_df("A", &[("Speed", "number"), ("Elapsed", "number"), ("Time", "string")], ms);
                        let time_scale = if total_spd_w > 0.0 { sum_dur_s / total_spd_w } else { 1.0 };
                        for (bucket, w) in speed_weights {
                            let pct = if total_spd_w > 0.0 { w * 100.0 / total_spd_w } else { 0.0 };
                            let sec = (w * time_scale).round() as i64;
                            let hms = format!("{:02}:{:02}:{:02}", sec / 3600, (sec % 3600) / 60, sec % 60);
                            push_df_row(&mut df, vec![Value::from(bucket), fnum(Some(pct)), Value::String(hms)]);
                        }
                        out.insert("35".to_owned(), PanelQueryResult { panel_id: 35, frames: vec![df], error: None, shared_from_panel_id: None });
                    }
                    if want(40) {
                        let mut df = empty_df("A", &[("coalesce", "number")], ms);
                        push_df_row(&mut df, vec![fnum(Some(regen_kwh))]);
                        out.insert("40".to_owned(), PanelQueryResult { panel_id: 40, frames: vec![df], error: None, shared_from_panel_id: None });
                    }
                }
                Err(e) => {
                    if want(35) { out.insert("35".to_owned(), err_panel(35, "A", e.clone())); }
                    if want(40) { out.insert("40".to_owned(), err_panel(40, "A", e)); }
                }
            }
        } else {
            // Exact parallel queries for short/medium spans (<= 350k rows)
            if want(35) {
                let q35 = format!(
                    "SELECT (ROUND((p.speed::double precision * {len_factor}) / 10.0) * 10)::bigint AS \"Speed\", \
                     count(*)::double precision * 100.0 / NULLIF(SUM(count(*)) OVER (), 0)::double precision AS \"Elapsed\", \
                     TO_CHAR(((count(*)::double precision * $4::double precision / NULLIF(SUM(count(*)) OVER (), 0)) || ' second')::interval, 'HH24:MI:SS') AS \"Time\" \
                     FROM positions p WHERE p.car_id = $1 AND p.drive_id IS NOT NULL AND p.date >= $2 AND p.date <= $3 \
                       AND p.speed IS NOT NULL AND (ROUND((p.speed::double precision * {len_factor}) / 10.0) * 10) > 0 \
                     GROUP BY 1 ORDER BY 1"
                );
                let t0 = Instant::now();
                let res = async {
                    let mut tx = begin_readonly_tx(&p4).await?;
                    let r = sqlx::query_as::<_, (i64, f64, String)>(&q35)
                        .bind(cid)
                        .bind(from_dt)
                        .bind(to_dt)
                        .bind(sum_dur_s)
                        .persistent(false)
                        .fetch_all(&mut *tx)
                        .await
                        .map_err(|e| format!("{e}"));
                    let _ = tx.rollback().await;
                    r
                }
                .await;
                let ms = t0.elapsed().as_millis() as u64;
                match res {
                    Ok(rows) => {
                        let mut df = empty_df("A", &[("Speed", "number"), ("Elapsed", "number"), ("Time", "string")], ms);
                        for (spd, pct, tm) in rows {
                            push_df_row(&mut df, vec![Value::from(spd), fnum(Some(pct)), Value::String(tm)]);
                        }
                        out.insert("35".to_owned(), PanelQueryResult { panel_id: 35, frames: vec![df], error: None, shared_from_panel_id: None });
                    }
                    Err(e) => { out.insert("35".to_owned(), err_panel(35, "A", e)); }
                }
            }
            if want(40) {
                let q40 = "WITH data AS ( \
                        SELECT p.power, extract(epoch FROM p.date - lag(p.date) OVER (PARTITION BY p.drive_id ORDER BY p.date)) AS seconds \
                        FROM positions p WHERE p.car_id = $1 AND p.drive_id IS NOT NULL AND p.date >= $2 AND p.date <= $3 AND p.power < 0 \
                    ) SELECT COALESCE(sum(power * (seconds / 3600.0)) * -1, 0)::float8 FROM data WHERE seconds IS NOT NULL AND seconds > 0 AND seconds < 1.5";
                let t0 = Instant::now();
                let res = async {
                    let mut tx = begin_readonly_tx(&p4).await?;
                    let r = sqlx::query_scalar::<_, f64>(q40)
                        .bind(cid)
                        .bind(from_dt)
                        .bind(to_dt)
                        .persistent(false)
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(|e| format!("{e}"));
                    let _ = tx.rollback().await;
                    r
                }
                .await;
                let ms = t0.elapsed().as_millis() as u64;
                match res {
                    Ok(val) => {
                        let mut df = empty_df("A", &[("coalesce", "number")], ms);
                        push_df_row(&mut df, vec![fnum(Some(val))]);
                        out.insert("40".to_owned(), PanelQueryResult { panel_id: 40, frames: vec![df], error: None, shared_from_panel_id: None });
                    }
                    Err(e) => { out.insert("40".to_owned(), err_panel(40, "A", e)); }
                }
            }
        }
    }

    // Fan out Geo + Elevation from Query 3
    let geo_rows_fallback = match geo_res {
        Ok(Some((rows, ms))) => {
            if want(4) {
                let mut df = empty_df("A", &[("time", "time"), ("drive_id", "number"), ("latitude", "number"), ("longitude", "number")], ms);
                for (ts, did, lat, lon, _, _, _) in &rows {
                    push_df_row(&mut df, vec![Value::from(*ts), Value::from(*did), fnum(Some(*lat)), fnum(Some(*lon))]);
                }
                out.insert("4".to_owned(), PanelQueryResult { panel_id: 4, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(8) {
                let elev_col = format!("elevation_{alt_u}");
                let mut df = empty_df("A", &[("time", "time"), (&elev_col, "number")], ms);
                for (ts, _, _, _, elev_opt, _, _) in &rows {
                    if let Some(el) = elev_opt {
                        push_df_row(&mut df, vec![Value::from(*ts), fnum(Some((el * alt_factor).round()))]);
                    }
                }
                out.insert("8".to_owned(), PanelQueryResult { panel_id: 8, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            Some((rows, ms))
        }
        Err(e) => {
            if want(4) { out.insert("4".to_owned(), err_panel(4, "A", e.clone())); }
            if want(8) { out.insert("8".to_owned(), err_panel(8, "A", e)); }
            None
        }
        Ok(None) => None,
    };

    // Fan out Drive Telemetry (P39), Temperatures (P6), and TPMS (P32) from Query 2
    match rest_res {
        Ok(Some((rows, ms))) => {
            if want(39) {
                let spd_col = format!("speed_{spd_u}");
                let rng_col = format!("range_{pref_range}_{len_u}");
                let est_col = format!("range_estimated_{len_u}");
                let mut df = empty_df(
                    "A",
                    &[
                        ("time", "time"),
                        (&spd_col, "number"),
                        ("power", "number"),
                        (&rng_col, "number"),
                        (&est_col, "number"),
                        ("battery_level", "number"),
                        ("usable_battery_level", "number"),
                        ("battery_heater", "number"),
                    ],
                    ms,
                );
                if rows.is_empty()
                    && let Some((ref g_rows, g_ms)) = geo_rows_fallback
                {
                    df.elapsed_ms = g_ms;
                    for (ts, _, _, _, _, spd, pwr) in g_rows {
                        push_df_row(
                            &mut df,
                            vec![
                                Value::from(*ts),
                                fnum(spd.map(|s| s * len_factor)),
                                fnum(*pwr),
                                Value::Null,
                                Value::Null,
                                Value::Null,
                                Value::Null,
                                Value::Null,
                            ],
                        );
                    }
                } else {
                    for r in &rows {
                        let pref_km = if pref_range == "rated" {
                            r.rated_battery_range_km
                        } else {
                            r.ideal_battery_range_km
                        };
                        push_df_row(
                            &mut df,
                            vec![
                                Value::from(r.ts_ms),
                                fnum(r.speed.map(|s| s * len_factor)),
                                fnum(r.power),
                                fnum(pref_km.map(|v| v * len_factor)),
                                fnum(r.est_battery_range_km.map(|v| v * len_factor)),
                                fnum(r.battery_level),
                                fnum(r.usable_battery_level),
                                r.battery_heater.map(Value::from).unwrap_or(Value::Null),
                            ],
                        );
                    }
                }
                out.insert("39".to_owned(), PanelQueryResult { panel_id: 39, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(6) {
                let out_c = format!("outside_temp_{temp_u}");
                let in_c = format!("inside_temp_{temp_u}");
                let drv_c = format!("driver_temp_{temp_u}");
                let psg_c = format!("passenger_temp_{temp_u}");
                let mut df = empty_df(
                    "A",
                    &[
                        ("time", "time"),
                        (&out_c, "number"),
                        (&in_c, "number"),
                        (&drv_c, "number"),
                        (&psg_c, "number"),
                        ("is_climate_on", "number"),
                        ("fan_status", "number"),
                    ],
                    ms,
                );
                for r in &rows {
                    push_df_row(
                        &mut df,
                        vec![
                            Value::from(r.ts_ms),
                            fnum(conv_t(r.outside_temp)),
                            fnum(conv_t(r.inside_temp)),
                            fnum(conv_t(r.driver_temp_setting)),
                            fnum(conv_t(r.passenger_temp_setting)),
                            r.is_climate_on.map(Value::from).unwrap_or(Value::Null),
                            fnum(r.fan_status),
                        ],
                    );
                }
                out.insert("6".to_owned(), PanelQueryResult { panel_id: 6, frames: vec![df], error: None, shared_from_panel_id: None });
            }
            if want(32) {
                let fl_c = format!("tpms_pressure_front_left_{press_u}");
                let fr_c = format!("tpms_pressure_front_right_{press_u}");
                let rl_c = format!("tpms_pressure_rear_left_{press_u}");
                let rr_c = format!("tpms_pressure_rear_right_{press_u}");
                let mut df = empty_df(
                    "A",
                    &[
                        ("time", "time"),
                        (&fl_c, "number"),
                        (&fr_c, "number"),
                        (&rl_c, "number"),
                        (&rr_c, "number"),
                    ],
                    ms,
                );
                for r in &rows {
                    if r.tpms_pressure_fl.is_some() {
                        push_df_row(
                            &mut df,
                            vec![
                                Value::from(r.ts_ms),
                                fnum(r.tpms_pressure_fl.map(|v| v * press_factor)),
                                fnum(r.tpms_pressure_fr.map(|v| v * press_factor)),
                                fnum(r.tpms_pressure_rl.map(|v| v * press_factor)),
                                fnum(r.tpms_pressure_rr.map(|v| v * press_factor)),
                            ],
                        );
                    }
                }
                out.insert("32".to_owned(), PanelQueryResult { panel_id: 32, frames: vec![df], error: None, shared_from_panel_id: None });
            }
        }
        Err(e) => {
            for pid in [39, 6, 32] {
                if want(pid) {
                    out.insert(pid.to_string(), err_panel(pid, "A", e.clone()));
                }
            }
        }
        Ok(None) => {}
    }

    out
}

#[cfg_attr(not(test), allow(dead_code))]
fn drive_details_all_sql(panel_id: i64) -> Option<&'static str> {
    match panel_id {
        38 => Some(
            "SELECT CONCAT_WS(' - ', round(convert_km(min(start_km)::numeric, '$length_unit')), round(convert_km(max(end_km)::numeric, '$length_unit'))) || ' $length_unit' AS \"Odometer\" FROM drives d WHERE d.car_id = $car_id AND $__timeFilter(d.start_date) AND d.end_date IS NOT NULL",
        ),
        14 => Some(
            "SELECT COALESCE(sum(extract(epoch FROM end_date - start_date)), 0) AS sec_diff FROM drives d WHERE d.car_id = $car_id AND $__timeFilter(d.start_date) AND d.end_date IS NOT NULL",
        ),
        35 => Some(
            "SELECT speed_section_$length_unit AS \"Speed\", SUM(seconds_elapsed) * 100.0 / NULLIF(SUM(SUM(seconds_elapsed)) OVER (), 0) AS \"Elapsed\", TO_CHAR((SUM(seconds_elapsed) || ' second')::interval, 'HH24:MI:SS') AS \"Time\" FROM (SELECT ROUND(convert_km(p.speed::numeric, '$length_unit') / 10, 0) * 10 AS speed_section_$length_unit, LEAST(GREATEST(EXTRACT(EPOCH FROM (LEAD(p.date) OVER (PARTITION BY p.drive_id ORDER BY p.date) - p.date)), 0), 300) AS seconds_elapsed FROM positions p JOIN drives d ON d.id = p.drive_id WHERE d.car_id = $car_id AND $__timeFilter(d.start_date) AND d.end_date IS NOT NULL AND p.car_id = $car_id AND p.date >= d.start_date - INTERVAL '5 minutes' AND p.date <= d.end_date + INTERVAL '5 minutes' AND p.speed IS NOT NULL) AS drivedata WHERE seconds_elapsed > 0 GROUP BY 1 ORDER BY 1",
        ),
        10 => Some(
            "SELECT convert_km(sum(distance)::numeric, '$length_unit') AS \"$length_unit\" FROM drives d WHERE d.car_id = $car_id AND $__timeFilter(d.start_date) AND d.end_date IS NOT NULL",
        ),
        12 => Some(
            "SELECT sum((start_${preferred_range}_range_km - end_${preferred_range}_range_km) * COALESCE(car.efficiency, 0.15)) FROM drives d JOIN cars car ON car.id = d.car_id WHERE d.car_id = $car_id AND $__timeFilter(d.start_date) AND d.end_date IS NOT NULL",
        ),
        40 => Some(
            "WITH data AS (SELECT p.power, extract(epoch FROM p.date - lag(p.date) OVER (PARTITION BY p.drive_id ORDER BY p.date)) AS seconds FROM positions p WHERE p.car_id = $car_id AND p.drive_id IS NOT NULL AND $__timeFilter(p.date) AND p.power < 0) SELECT COALESCE(sum(power * (seconds / 3600.0)) * -1, 0) FROM data WHERE seconds IS NOT NULL AND seconds > 0 AND seconds < 5",
        ),
        18 => Some(
            "SELECT sum((start_${preferred_range}_range_km - end_${preferred_range}_range_km) * COALESCE(car.efficiency, 0.15) * 1000) / NULLIF(convert_km(sum(distance)::numeric, '$length_unit'), 0) AS \"$length_unit\" FROM drives d JOIN cars car ON car.id = d.car_id WHERE d.car_id = $car_id AND $__timeFilter(d.start_date) AND d.end_date IS NOT NULL",
        ),
        _ => None,
    }
}

fn parse_interval_secs(raw: &str, from_ms: i64, to_ms: i64) -> i64 {
    const MAX_INTERVAL_SECS: i64 = 365 * 86_400;
    let s = raw.trim().trim_matches('\'').to_ascii_lowercase();
    if s.is_empty() || s == "auto" || s == "$__interval" {
        return match auto_interval_for_span(from_ms, to_ms).as_str() {
            "1 minute" => 60,
            "5 minutes" => 300,
            "30 minutes" => 1800,
            "2 hours" => 7200,
            "12 hours" => 43200,
            _ => 86400,
        };
    }
    if let Some((num, unit)) = split_compact_interval(&s) {
        let n = (num.min(MAX_INTERVAL_SECS as u64)) as i64;
        let secs = match unit {
            "seconds" => n.max(1),
            "minutes" => n.saturating_mul(60).max(60),
            "hours" => n.saturating_mul(3600).max(60),
            "days" => n.saturating_mul(86_400).max(60),
            "weeks" => n.saturating_mul(7 * 86_400).max(60),
            "months" => n.saturating_mul(30 * 86_400).max(60),
            "years" => MAX_INTERVAL_SECS,
            _ => 21_600,
        };
        return secs.clamp(1, MAX_INTERVAL_SECS);
    }
    let mut parts = s.split_whitespace();
    if let (Some(num_s), Some(unit_s), None) = (parts.next(), parts.next(), parts.next())
        && let Ok(n) = num_s.parse::<i64>()
    {
        let n = n.clamp(1, MAX_INTERVAL_SECS);
        let mult = match unit_s {
            "s" | "sec" | "secs" | "second" | "seconds" => Some(1i64),
            "m" | "min" | "mins" | "minute" | "minutes" => Some(60i64),
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600i64),
            "d" | "day" | "days" => Some(86_400i64),
            "w" | "wk" | "wks" | "week" | "weeks" => Some(7 * 86_400i64),
            _ => None,
        };
        if let Some(m) = mult {
            let secs = n.saturating_mul(m);
            return if m == 1 {
                secs.clamp(1, MAX_INTERVAL_SECS)
            } else {
                secs.clamp(60, MAX_INTERVAL_SECS)
            };
        }
    }
    21_600
}

/// Execute all three Projected Range (`riqUfXgRz`) panels via a single-pass bucketed scan
/// over `positions` and `charges`, eliminating 6x redundant table scans.
async fn execute_projected_range_fast(
    pool: &PgPool,
    from_ms: i64,
    to_ms: i64,
    vars: &HashMap<String, String>,
    filter_set: &Option<HashSet<i64>>,
) -> HashMap<String, PanelQueryResult> {
    let cid: i16 = vars.get("car_id").and_then(|s| s.parse().ok()).unwrap_or(1);
    let pref_range = if vars.get("preferred_range").is_some_and(|s| s == "rated") {
        "rated"
    } else {
        "ideal"
    };
    let len_u = if vars.get("length_unit").is_some_and(|s| s == "mi") {
        "mi"
    } else {
        "km"
    };
    let len_factor = if len_u == "mi" { 0.621_371_192 } else { 1.0 };
    let temp_u = if vars.get("temp_unit").is_some_and(|s| s.eq_ignore_ascii_case("F")) {
        "F"
    } else {
        "C"
    };
    let (lo_ms, hi_ms) = if from_ms <= to_ms { (from_ms, to_ms) } else { (to_ms, from_ms) };
    let from_dt = DateTime::<Utc>::from_timestamp_millis(lo_ms)
        .unwrap_or_else(Utc::now)
        .naive_utc();
    let to_dt = DateTime::<Utc>::from_timestamp_millis(hi_ms)
        .unwrap_or_else(Utc::now)
        .naive_utc();
    let bucket_secs = parse_interval_secs(
        vars.get("interval").map(String::as_str).unwrap_or("6h"),
        lo_ms,
        hi_ms,
    ) as f64;
    let rng_col = if pref_range == "rated" {
        "rated_battery_range_km"
    } else {
        "ideal_battery_range_km"
    };

    let want = |id: i64| filter_set.as_ref().is_none_or(|s| s.contains(&id));
    let t0 = Instant::now();
    let sql = format!(
        "WITH pos AS ( \
            SELECT date_bin(make_interval(secs => $4), date, TIMESTAMP '1970-01-01 00:00:00') AS b, \
                sum({rng_col})::float8 AS sum_rng, max({rng_col})::float8 AS max_rng, \
                sum(battery_level)::float8 AS sum_batt, count(battery_level)::bigint AS cnt_batt, \
                max(battery_level)::float8 AS max_batt, \
                sum(coalesce(usable_battery_level, battery_level))::float8 AS sum_u_a, \
                count(coalesce(usable_battery_level, battery_level))::bigint AS cnt_u_a, \
                sum(coalesce(usable_battery_level, battery_level))::float8 AS sum_u_b, \
                count(coalesce(usable_battery_level, battery_level))::bigint AS cnt_u_b, \
                sum(odometer)::float8 AS sum_odo, count(odometer)::bigint AS cnt_odo, \
                sum(outside_temp)::float8 AS sum_temp, count(outside_temp)::bigint AS cnt_temp \
            FROM positions \
            WHERE car_id = $1 AND date >= $2 AND date <= $3 AND ideal_battery_range_km IS NOT NULL \
            GROUP BY 1 \
        ), chg AS ( \
            SELECT date_bin(make_interval(secs => $4), c.date, TIMESTAMP '1970-01-01 00:00:00') AS b, \
                sum(c.{rng_col})::float8 AS sum_rng, max(c.{rng_col})::float8 AS max_rng, \
                sum(c.battery_level)::float8 AS sum_batt, count(c.battery_level)::bigint AS cnt_batt, \
                max(c.battery_level)::float8 AS max_batt, \
                sum(coalesce(c.usable_battery_level, c.battery_level))::float8 AS sum_u_a, \
                count(coalesce(c.usable_battery_level, c.battery_level))::bigint AS cnt_u_a, \
                sum(c.battery_level)::float8 AS sum_u_b, \
                count(c.battery_level)::bigint AS cnt_u_b \
            FROM charges c \
            JOIN charging_processes p ON p.id = c.charging_process_id \
            WHERE p.car_id = $1 AND c.date >= $2 AND c.date <= $3 \
            GROUP BY 1 \
        ) \
        SELECT b, sum(sum_rng)::float8, max(max_rng)::float8, sum(sum_batt)::float8, \
            sum(cnt_batt)::bigint, max(max_batt)::float8, sum(sum_u_a)::float8, sum(cnt_u_a)::bigint, \
            sum(sum_u_b)::float8, sum(cnt_u_b)::bigint, sum(sum_odo)::float8, sum(cnt_odo)::bigint, \
            sum(sum_temp)::float8, sum(cnt_temp)::bigint \
        FROM ( \
            SELECT b, sum_rng, max_rng, sum_batt, cnt_batt, max_batt, sum_u_a, cnt_u_a, sum_u_b, cnt_u_b, sum_odo, cnt_odo, sum_temp, cnt_temp FROM pos \
            UNION ALL \
            SELECT b, sum_rng, max_rng, sum_batt, cnt_batt, max_batt, sum_u_a, cnt_u_a, sum_u_b, cnt_u_b, NULL::float8, 0::bigint, NULL::float8, 0::bigint FROM chg \
        ) u GROUP BY b ORDER BY b ASC"
    );

    type BucketRow = (
        NaiveDateTime,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<i64>,
        Option<f64>,
        Option<f64>,
        Option<i64>,
        Option<f64>,
        Option<i64>,
        Option<f64>,
        Option<i64>,
        Option<f64>,
        Option<i64>,
    );

    let res = async {
        let mut tx = begin_readonly_tx(pool).await?;
        let r = sqlx::query_as::<_, BucketRow>(&sql)
            .bind(cid)
            .bind(from_dt)
            .bind(to_dt)
            .bind(bucket_secs)
            .persistent(false)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| format!("{e}"));
        let _ = tx.rollback().await;
        r
    }
    .await;

    let ms = t0.elapsed().as_millis() as u64;
    let mut out: HashMap<String, PanelQueryResult> = HashMap::new();
    match res {
        Ok(rows) => {
            let p2a_col = format!("Projected {pref_range} range [{len_u}]");
            let p2b_col = format!("Mileage [{len_u}]");
            let pa1_col = format!("Projected Range (using usable_battery_level) [{len_u}]");
            let pa2_col = format!("Projected Range (using battery_level)[{len_u}]");
            let p5b_col = format!("Outdoor Temperature [°{temp_u}]");

            let mut df_2a = want(2).then(|| empty_df("A", &[("time", "time"), (&p2a_col, "number")], ms));
            let mut df_2b = want(2).then(|| empty_df("B", &[("time", "time"), (&p2b_col, "number")], ms));
            let mut df_pa = (want(6) || want(5))
                .then(|| empty_df("A", &[("time", "time"), (&pa1_col, "number"), (&pa2_col, "number")], ms));
            let mut df_6b = want(6).then(|| empty_df("B", &[("time", "time"), ("Battery Level [%]", "number"), ("Usable Battery Level [%]", "number")], ms));
            let mut df_5b = want(5).then(|| empty_df("B", &[("time", "time"), (&p5b_col, "number")], ms));

            for (b, sum_rng, max_rng, sum_batt, cnt_batt, max_batt, sum_u_a, cnt_u_a, sum_u_b, cnt_u_b, sum_odo, cnt_odo, sum_temp, cnt_temp) in rows {
                let ts = Value::from(b.and_utc().timestamp_millis());
                if let (Some(d2a), Some(d2b)) = (df_2a.as_mut(), df_2b.as_mut()) {
                    if let (Some(sr), Some(su)) = (sum_rng, sum_u_a)
                        && su != 0.0
                    {
                        push_df_row(d2a, vec![ts.clone(), fnum(Some((sr / su) * 100.0 * len_factor))]);
                    }
                    if let (Some(so), Some(co)) = (sum_odo, cnt_odo)
                        && co > 0
                    {
                        push_df_row(d2b, vec![ts.clone(), fnum(Some((so / co as f64) * len_factor))]);
                    }
                }
                if let Some(dpa) = df_pa.as_mut() {
                    let v1 = match (sum_rng, sum_batt, cnt_batt, sum_u_a, cnt_u_a) {
                        (Some(sr), Some(sb), Some(cb), Some(su), Some(cu))
                            if sb != 0.0 && cb > 0 && cu > 0 =>
                        {
                            let base = (sr / sb) * 100.0;
                            let avg_b = sb / cb as f64;
                            let avg_u = su / cu as f64;
                            Some((base - base * (avg_b - avg_u) / 100.0) * len_factor)
                        }
                        _ => None,
                    };
                    let v2 = match (max_rng, max_batt) {
                        (Some(mr), Some(mb)) if mb != 0.0 => Some((mr / mb) * 100.0 * len_factor),
                        _ => None,
                    };
                    push_df_row(dpa, vec![ts.clone(), fnum(v1), fnum(v2)]);
                }
                if let Some(d6b) = df_6b.as_mut() {
                    let avg_b = match (sum_batt, cnt_batt) {
                        (Some(s), Some(c)) if c > 0 => Some(s / c as f64),
                        _ => None,
                    };
                    let avg_u = match (sum_u_b, cnt_u_b) {
                        (Some(s), Some(c)) if c > 0 => Some(s / c as f64),
                        _ => None,
                    };
                    push_df_row(d6b, vec![ts.clone(), fnum(avg_b), fnum(avg_u)]);
                }
                if let Some(d5b) = df_5b.as_mut()
                    && let (Some(st), Some(ct)) = (sum_temp, cnt_temp)
                    && ct > 0
                {
                    let avg_c = st / ct as f64;
                    let tv = if temp_u == "F" { avg_c * 1.8 + 32.0 } else { avg_c };
                    push_df_row(d5b, vec![ts, fnum(Some(tv))]);
                }
            }

            if let (Some(a), Some(b)) = (df_2a, df_2b) {
                out.insert("2".to_owned(), PanelQueryResult { panel_id: 2, frames: vec![a, b], error: None, shared_from_panel_id: None });
            }
            if want(6) && let (Some(a), Some(b)) = (df_pa.as_ref(), df_6b) {
                out.insert("6".to_owned(), PanelQueryResult { panel_id: 6, frames: vec![a.clone(), b], error: None, shared_from_panel_id: None });
            }
            if want(5) && let (Some(a), Some(b)) = (df_pa, df_5b) {
                out.insert("5".to_owned(), PanelQueryResult { panel_id: 5, frames: vec![a, b], error: None, shared_from_panel_id: None });
            }
        }
        Err(e) => {
            for pid in [2i64, 6, 5] {
                if want(pid) {
                    out.insert(pid.to_string(), err_panel(pid, "A", e.clone()));
                }
            }
        }
    }
    out
}

/// Execute all requested panels of a normalized Grafana dashboard with bounded concurrency,
/// per-panel timeFrom, shared-target dedup, and batched read-only transactions.
pub async fn query_grafana_dashboard(
    pool: &PgPool,
    norm: &NormalizedDashboard,
    uid: &str,
    req: &GrafanaQueryRequest,
) -> Result<GrafanaQueryResponse> {
    let t0 = Instant::now();
    let (mut from_ms, mut to_ms) = resolve_time_bounds(req, &norm.time_from);
    let (mut vars, mut var_texts, trusted_raw, _, hidden_var_err) =
        resolve_dashboard_vars_full(pool, norm, req, from_ms, to_ms).await;
    let tz_mins = req.tz_offset_mins.unwrap_or(0);

    // Scope internal detail dashboards automatically to the requested record OR latest record in [from_ms, to_ms]
    let mut from_dt = DateTime::<Utc>::from_timestamp_millis(from_ms).map(|dt| dt.naive_utc());
    let mut to_dt = DateTime::<Utc>::from_timestamp_millis(to_ms).map(|dt| dt.naive_utc());
    if let (Some(f), Some(t)) = (from_dt, to_dt)
        && f > t
    {
        from_dt = Some(t);
        to_dt = Some(f);
    }

    let is_all_drives = uid == "zm7wN6Zgz"
        && req
            .vars
            .get("drive_id")
            .is_some_and(|v| v.eq_ignore_ascii_case("all"));

    if uid == "zm7wN6Zgz" {
        if is_all_drives {
            vars.insert("drive_id".to_owned(), "all".to_owned());
            var_texts.insert("drive_id".to_owned(), "All".to_owned());
        } else {
            let cid: i16 = vars.get("car_id").and_then(|s| s.parse().ok()).unwrap_or(1);
            let req_did = req.vars.get("drive_id").and_then(|s| s.parse::<i32>().ok());
            let valid_drive: Option<(i32, NaiveDateTime, Option<NaiveDateTime>)> = if let Some(did) = req_did {
                sqlx::query_as(
                    "SELECT id, start_date, end_date FROM public.drives WHERE id = $1 AND car_id = $2",
                )
                .bind(did)
                .bind(cid)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            let target_drive = if valid_drive.is_some() {
                valid_drive
            } else {
                let in_window: Option<(i32, NaiveDateTime, Option<NaiveDateTime>)> = if let (Some(f), Some(t)) = (from_dt, to_dt) {
                    sqlx::query_as(
                        "SELECT id, start_date, end_date FROM public.drives WHERE car_id = $1 AND end_date IS NOT NULL AND start_date >= $2 AND start_date <= $3 ORDER BY start_date DESC LIMIT 1",
                    )
                    .bind(cid)
                    .bind(f)
                    .bind(t)
                    .fetch_optional(pool)
                    .await
                    .ok()
                    .flatten()
                } else {
                    None
                };
                if in_window.is_some() || req.from_ms.is_some() {
                    in_window
                } else {
                    sqlx::query_as(
                        "SELECT id, start_date, end_date FROM public.drives WHERE car_id = $1 AND end_date IS NOT NULL ORDER BY start_date DESC LIMIT 1",
                    )
                    .bind(cid)
                    .fetch_optional(pool)
                    .await
                    .ok()
                    .flatten()
                }
            };
            if let Some((did, sd, ed)) = target_drive {
                vars.insert("drive_id".to_owned(), did.to_string());
                var_texts.insert("drive_id".to_owned(), did.to_string());
                let sd_ms = sd.and_utc().timestamp_millis();
                let ed_ms = ed.map(|d| d.and_utc().timestamp_millis()).unwrap_or_else(|| Utc::now().timestamp_millis());
                // Preserve zoom if caller specified a strict sub-interval inside this drive
                let is_zoom = req.from_ms.is_some()
                    && req.to_ms.is_some()
                    && from_ms >= sd_ms - 1_000
                    && to_ms <= ed_ms + 1_000
                    && from_ms < to_ms;
                if !is_zoom {
                    from_ms = sd_ms - 1_000;
                    to_ms = ed_ms + 1_000;
                }
            } else {
                vars.insert("drive_id".to_owned(), "-1".to_owned());
                from_ms = 0;
                to_ms = 0;
            }
        }
    } else if uid == "BHhxFeZRz" {
        let cid: i16 = vars.get("car_id").and_then(|s| s.parse().ok()).unwrap_or(1);
        let req_chid = req
            .vars
            .get("charging_process_id")
            .and_then(|s| s.parse::<i32>().ok());
        let valid_charge: Option<(i32, NaiveDateTime, Option<NaiveDateTime>)> = if let Some(chid) = req_chid {
            sqlx::query_as(
                "SELECT id, start_date, end_date FROM public.charging_processes WHERE id = $1 AND car_id = $2",
            )
            .bind(chid)
            .bind(cid)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
        } else {
            None
        };
        let target_charge = if valid_charge.is_some() {
            valid_charge
        } else {
            let in_window: Option<(i32, NaiveDateTime, Option<NaiveDateTime>)> = if let (Some(f), Some(t)) = (from_dt, to_dt) {
                sqlx::query_as(
                    "SELECT id, start_date, end_date FROM public.charging_processes WHERE car_id = $1 AND start_date >= $2 AND start_date <= $3 ORDER BY start_date DESC LIMIT 1",
                )
                .bind(cid)
                .bind(f)
                .bind(t)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            if in_window.is_some() || req.from_ms.is_some() {
                in_window
            } else {
                sqlx::query_as(
                    "SELECT id, start_date, end_date FROM public.charging_processes WHERE car_id = $1 ORDER BY start_date DESC LIMIT 1",
                )
                .bind(cid)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten()
            }
        };
        if let Some((chid, sd, ed)) = target_charge {
            vars.insert("charging_process_id".to_owned(), chid.to_string());
            var_texts.insert("charging_process_id".to_owned(), chid.to_string());
            let sd_ms = sd.and_utc().timestamp_millis();
            let ed_ms = ed.map(|d| d.and_utc().timestamp_millis()).unwrap_or_else(|| Utc::now().timestamp_millis());
            let is_zoom = req.from_ms.is_some()
                && req.to_ms.is_some()
                && from_ms >= sd_ms - 1_000
                && to_ms <= ed_ms + 1_000
                && from_ms < to_ms;
            if !is_zoom {
                from_ms = sd_ms - 1_000;
                to_ms = ed_ms + 1_000;
            }
        } else {
            vars.insert("charging_process_id".to_owned(), "-1".to_owned());
            from_ms = 0;
            to_ms = 0;
        }
    }

    let filter_set: Option<HashSet<i64>> = req
        .panel_ids
        .as_ref()
        .map(|ids| ids.iter().copied().collect());

    if is_all_drives {
        let out_panels = execute_drive_details_all_fast(pool, from_ms, to_ms, &vars, &filter_set).await;
        return Ok(GrafanaQueryResponse {
            uid: uid.to_owned(),
            from_ms,
            to_ms,
            resolved_vars: vars,
            resolved_var_texts: var_texts,
            panels: out_panels,
            elapsed_ms: t0.elapsed().as_millis() as u64,
            cached: false,
        });
    }

    if uid == "riqUfXgRz" && norm.source == "builtin" {
        let out_panels = execute_projected_range_fast(pool, from_ms, to_ms, &vars, &filter_set).await;
        return Ok(GrafanaQueryResponse {
            uid: uid.to_owned(),
            from_ms,
            to_ms,
            resolved_vars: vars,
            resolved_var_texts: var_texts,
            panels: out_panels,
            elapsed_ms: t0.elapsed().as_millis() as u64,
            cached: false,
        });
    }

    let dash_span_ms = from_ms.max(to_ms).saturating_sub(from_ms.min(to_ms));

    // Collect every panel referenced as a shared source (whether `-- Dashboard --` or `-- Mixed --` per-target)
    let mut source_panel_ids: HashSet<i64> = HashSet::new();
    for p in &norm.panels {
        if let Some(fs) = &filter_set
            && !fs.contains(&p.id)
        {
            continue;
        }
        for t in &p.targets {
            if let Some(pid) = t.shared_panel_id {
                source_panel_ids.insert(pid);
            }
        }
        let has_mixed_shared = !p.datasource_shared && p.targets.iter().any(|t| t.shared_panel_id.is_some());
        if !p.datasource_shared && !has_mixed_shared && !p.targets.is_empty() {
            source_panel_ids.insert(p.id);
        }
    }

    // Phase 1: execute standalone SQL source panels (adaptive 2..=3 workers reserving >=1 fast-lane connection)
    let vars_arc = Arc::new(vars);
    let texts_arc = Arc::new(var_texts);
    let trusted_arc = Arc::new(trusted_raw);
    let hidden_err_arc = Arc::new(hidden_var_err);
    let dash_uid = uid.to_owned();
    let max_conns = pool.options().get_max_connections() as usize;
    let worker_cap = if max_conns >= 4 {
        3
    } else {
        2.min(max_conns.max(1))
    };
    let sem = Arc::new(Semaphore::new(worker_cap));
    let mut handles = Vec::new();
    let user_has_from = req.from_ms.is_some();
    let shared_src_ids: std::collections::HashSet<i64> = norm
        .panels
        .iter()
        .flat_map(|other| other.targets.iter().filter_map(|t| t.shared_panel_id))
        .collect();
    for p in norm.panels.clone() {
        let has_mixed_shared = !p.datasource_shared && p.targets.iter().any(|t| t.shared_panel_id.is_some());
        if !source_panel_ids.contains(&p.id) || p.datasource_shared || has_mixed_shared {
            continue;
        }
        let pool_c = pool.clone();
        let sem_c = Arc::clone(&sem);
        let vars_c = Arc::clone(&vars_arc);
        let texts_c = Arc::clone(&texts_arc);
        let trusted_c = Arc::clone(&trusted_arc);
        let hidden_err_c = Arc::clone(&hidden_err_arc);
        let uid_c = dash_uid.clone();
        let is_shared_src = shared_src_ids.contains(&p.id);
        let exec_mode = QueryExecMode::from_panel(&p.panel_type, is_shared_src);
        let panel_from_ms = match p.time_from.as_deref() {
            Some("6M") if user_has_from => from_ms,
            Some(tf) => parse_panel_time_from(tf, to_ms),
            None => from_ms,
        };
        let panel_span_ms = to_ms
            .max(panel_from_ms)
            .saturating_sub(to_ms.min(panel_from_ms))
            .max(dash_span_ms);
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire_owned().await.ok();
            let mut frames = Vec::new();
            let mut panel_err: Option<String> = None;
            let mut tx_opt = match begin_readonly_tx(&pool_c).await {
                Ok(tx) => Some(tx),
                Err(e) => {
                    panel_err = Some(e);
                    None
                }
            };

            for (idx, t) in p.targets.iter().enumerate() {
                if t.raw_sql.contains("$aux")
                    && let Some(ref verr) = *hidden_err_c
                    && vars_c.get("aux").is_none_or(String::is_empty)
                {
                    panel_err = Some(verr.clone());
                    frames.push(ColumnarDataFrame {
                        ref_id: t.ref_id.clone(),
                        columns: Vec::new(),
                        cols: Vec::new(),
                        row_count: 0,
                        elapsed_ms: 0,
                        error: Some(verr.clone()),
                    });
                    continue;
                }
                let raw_sql = optimize_panel_raw_sql(&uid_c, p.id, &t.ref_id, panel_span_ms, &t.raw_sql);
                let compiled = compile_grafana_sql_with_texts(
                    &raw_sql,
                    panel_from_ms,
                    to_ms,
                    tz_mins,
                    &vars_c,
                    &texts_c,
                    &trusted_c,
                );
                if let Some(ref mut tx) = tx_opt {
                    match execute_on_conn(tx, &t.ref_id, &compiled, exec_mode).await {
                        Ok(df) => frames.push(df),
                        Err(e) => {
                            panel_err = Some(e.clone());
                            frames.push(ColumnarDataFrame {
                                ref_id: t.ref_id.clone(),
                                columns: Vec::new(),
                                cols: Vec::new(),
                                row_count: 0,
                                elapsed_ms: 0,
                                error: Some(e),
                            });
                            if idx + 1 < p.targets.len() {
                                if let Some(prev_tx) = tx_opt.take() {
                                    let _ = prev_tx.rollback().await;
                                }
                                match begin_readonly_tx(&pool_c).await {
                                    Ok(new_tx) => tx_opt = Some(new_tx),
                                    Err(be) => {
                                        panel_err = Some(be);
                                    }
                                }
                            }
                        }
                    }
                } else {
                    let e = panel_err.clone().unwrap_or_else(|| "pool error".to_owned());
                    frames.push(ColumnarDataFrame {
                        ref_id: t.ref_id.clone(),
                        columns: Vec::new(),
                        cols: Vec::new(),
                        row_count: 0,
                        elapsed_ms: 0,
                        error: Some(e),
                    });
                }
            }
            if let Some(tx) = tx_opt {
                let _ = tx.rollback().await;
            }
            (
                p.id,
                PanelQueryResult {
                    panel_id: p.id,
                    frames,
                    error: panel_err,
                    shared_from_panel_id: None,
                },
            )
        }));
    }

    let mut computed: HashMap<i64, PanelQueryResult> = HashMap::new();
    for h in handles {
        if let Ok((pid, res)) = h.await {
            computed.insert(pid, res);
        }
    }

    // Phase 2: assemble shared (`-- Dashboard --`) panels without duplicating frame arrays,
    // plus `-- Mixed --` panels that combine shared frames with SQL targets.
    let mut out_panels: HashMap<String, PanelQueryResult> = HashMap::new();
    for p in &norm.panels {
        if let Some(fs) = &filter_set
            && !fs.contains(&p.id)
        {
            continue;
        }
        let has_mixed_shared = !p.datasource_shared && p.targets.iter().any(|t| t.shared_panel_id.is_some());
        if p.datasource_shared {
            if let Some(src_id) = p.targets.first().and_then(|t| t.shared_panel_id)
                && let Some(src_res) = computed.get(&src_id)
            {
                out_panels.insert(
                    p.id.to_string(),
                    PanelQueryResult {
                        panel_id: p.id,
                        frames: Vec::new(),
                        error: src_res.error.clone(),
                        shared_from_panel_id: Some(src_id),
                    },
                );
            }
        } else if has_mixed_shared {
            let panel_from_ms = match p.time_from.as_deref() {
                Some("6M") if user_has_from => from_ms,
                Some(tf) => parse_panel_time_from(tf, to_ms),
                None => from_ms,
            };
            let exec_mode = QueryExecMode::from_panel(&p.panel_type, false);
            let mut frames = Vec::new();
            let mut panel_err: Option<String> = None;
            for t in &p.targets {
                if let Some(src_id) = t.shared_panel_id {
                    if let Some(src_res) = computed.get(&src_id) {
                        for mut df in src_res.frames.clone() {
                            df.ref_id = t.ref_id.clone();
                            frames.push(df);
                        }
                    }
                } else if !t.raw_sql.trim().is_empty() {
                    let compiled = compile_grafana_sql_with_texts(
                        &t.raw_sql,
                        panel_from_ms,
                        to_ms,
                        tz_mins,
                        &vars_arc,
                        &texts_arc,
                        &trusted_arc,
                    );
                    match execute_readonly_query_mode(pool, &t.ref_id, &compiled, exec_mode).await {
                        Ok(df) => frames.push(df),
                        Err(e) => {
                            panel_err = Some(e.clone());
                            frames.push(ColumnarDataFrame {
                                ref_id: t.ref_id.clone(),
                                columns: Vec::new(),
                                cols: Vec::new(),
                                row_count: 0,
                                elapsed_ms: 0,
                                error: Some(e),
                            });
                        }
                    }
                }
            }
            out_panels.insert(
                p.id.to_string(),
                PanelQueryResult {
                    panel_id: p.id,
                    frames,
                    error: panel_err,
                    shared_from_panel_id: p.targets.iter().find_map(|t| t.shared_panel_id),
                },
            );
        } else if shared_src_ids.contains(&p.id) {
            if let Some(res) = computed.get(&p.id).cloned() {
                out_panels.insert(p.id.to_string(), res);
            }
        } else if let Some(res) = computed.remove(&p.id) {
            out_panels.insert(p.id.to_string(), res);
        }
    }

    let resolved_vars = Arc::try_unwrap(vars_arc).unwrap_or_else(|a| (*a).clone());
    let resolved_var_texts = Arc::try_unwrap(texts_arc).unwrap_or_else(|a| (*a).clone());

    Ok(GrafanaQueryResponse {
        uid: uid.to_owned(),
        from_ms,
        to_ms,
        resolved_vars,
        resolved_var_texts,
        panels: out_panels,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        cached: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_all_grafana_macros_and_blocks_writes() {
        let mut vars = HashMap::new();
        vars.insert("car_id".to_owned(), "2".to_owned());
        vars.insert("preferred_range".to_owned(), "ideal".to_owned());
        vars.insert("length_unit".to_owned(), "km".to_owned());
        vars.insert("geofence".to_owned(), "-1".to_owned());
        vars.insert("interval".to_owned(), "5m".to_owned());

        let sql = "SELECT $__timeGroupAlias(date, $interval, NULL), avg(${preferred_range}_battery_range_km), '${bucket_width:text}' AS bw FROM positions WHERE car_id = $car_id AND $__timeFilter(COALESCE(date, NOW())) AND ('$geofence' = '-1')";
        let mut texts = HashMap::new();
        texts.insert("bucket_width".to_owned(), "2h".to_owned());
        vars.insert("bucket_width".to_owned(), "7200".to_owned());
        let out = compile_grafana_sql_with_texts(
            sql,
            1_700_000_000_000,
            1_700_086_400_000,
            480,
            &vars,
            &texts,
            &HashSet::new(),
        );

        assert!(out.contains("date_bin('5 minutes'::interval, date, TIMESTAMP '1970-01-01 00:00:00') AS time"));
        assert!(out.contains("avg(ideal_battery_range_km)"));
        assert!(out.contains("'2h' AS bw"));
        assert!(out.contains("WHERE car_id = 2"));
        assert!(out.contains("COALESCE(date, NOW()) >="));
        assert!(validate_read_only_sql(&out).is_ok());

        assert!(validate_read_only_sql("SHOW timezone").is_ok());
        assert!(validate_read_only_sql("SHOW timezone; DROP TABLE cars").is_err());
        assert!(validate_read_only_sql("DELETE FROM cars").is_err());
        assert!(validate_read_only_sql("SELECT 1; DROP TABLE cars").is_err());
    }

    #[test]
    fn sanitizes_malicious_var_values() {
        assert_eq!(sanitize_var_value("car_id", "1; DROP TABLE cars", false), "1");
        assert_eq!(sanitize_var_value("preferred_range", "ideal; --", false), "ideal");
        assert_eq!(sanitize_var_value("length_unit", "invalid", false), "km");
        assert_eq!(sanitize_var_value("alternative_length_unit", "m", false), "m");
        assert_eq!(sanitize_var_value("alternative_length_unit", "ft", false), "ft");
        assert_eq!(sanitize_var_value("alternative_length_unit", "km", false), "m");
        assert_eq!(sanitize_var_value("cost", "", false), "");
        assert_eq!(sanitize_var_value("cost", "12.5", false), "12.5");
        assert_eq!(sanitize_var_value("action_filter", "AC, DC", false), "'AC','DC'");
        assert_eq!(sanitize_var_value("action_filter", "", false), "''");
        assert_eq!(sanitize_var_value("min_duration_min", "bad", false), "0");
    }

    #[test]
    fn parses_custom_options_and_normalizes_query_vars() {
        let opts = parse_custom_options("no : 0, yes : 1");
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].text, "no");
        assert_eq!(opts[0].value, "0");
        assert_eq!(opts[1].text, "yes");
        assert_eq!(opts[1].value, "1");

        let plain = parse_custom_options("day,week,month");
        assert_eq!(plain.len(), 3);
        assert_eq!(plain[2].value, "month");

        let raw = serde_json::json!({
            "uid": "t1",
            "title": "Test",
            "templating": {
                "list": [
                    {
                        "name": "period",
                        "type": "custom",
                        "query": "day,week,month",
                        "current": {"value": "month"}
                    },
                    {
                        "name": "charge_type",
                        "type": "custom",
                        "multi": true,
                        "includeAll": true,
                        "query": "AC, DC"
                    },
                    {
                        "name": "speed_unit",
                        "type": "query",
                        "hide": 2,
                        "query": "SELECT 'km/h'"
                    }
                ]
            },
            "panels": [
                {
                    "id": 1,
                    "type": "stat",
                    "targets": [{"refId": "A", "rawSql": "SELECT $__timeFrom(), $__timeTo()"}]
                }
            ]
        });

        let norm = normalize_dashboard(&raw, "", "builtin").unwrap();
        assert_eq!(norm.templating[0].options.len(), 3);
        assert_eq!(norm.templating[0].current.as_deref(), Some("month"));
        assert_eq!(norm.templating[1].current.as_deref(), Some("$__all"));
        assert_eq!(norm.templating[2].current, None);

        let compiled = compile_grafana_sql(
            &norm.panels[0].targets[0].raw_sql,
            1_700_000_000_000,
            1_700_086_400_000,
            0,
            &HashMap::new(),
            &HashSet::new(),
        );
        assert!(compiled.starts_with("SELECT '2023-"));
        assert!(!compiled.contains("TIMESTAMPTZ"));
    }

    #[test]
    fn infers_missing_gridpos_and_parses_months_and_object_queries() {
        let loc_raw: Value = serde_json::from_str(include_str!("../../../dashboards_builtin/locations.json")).unwrap();
        let norm_loc = normalize_dashboard(&loc_raw, "", "builtin").unwrap();
        let p12 = norm_loc.panels.iter().find(|p| p.id == 12).unwrap();
        assert_eq!(p12.grid_pos["x"], 0);
        assert_eq!(p12.grid_pos["y"], 0);
        assert_eq!(p12.grid_pos["w"], 6);
        assert_eq!(p12.grid_pos["h"], 3);

        let ds_raw: Value = serde_json::from_str(include_str!("../../../dashboards_builtin/drive-stats.json")).unwrap();
        let norm_ds = normalize_dashboard(&ds_raw, "", "builtin").unwrap();
        let p34 = norm_ds.panels.iter().find(|p| p.id == 34).unwrap();
        let p35 = norm_ds.panels.iter().find(|p| p.id == 35).unwrap();
        assert_eq!(p34.time_from.as_deref(), Some("7d"));
        assert_eq!(p35.time_from.as_deref(), Some("30d"));

        // Verify month parsing (`3M`, `6M`)
        let to_ms = 1_700_000_000_000i64;
        let from_6m = parse_relative_time("now-6M", to_ms);
        assert_eq!(to_ms - from_6m, 6 * 30 * 86400 * 1000);
        assert_eq!(split_compact_interval("3M"), Some((3, "months")));

        // Verify compact_cols_half preserves half the rows uniformly
        let mut cols = vec![(0..10).map(|i| serde_json::json!(i)).collect::<Vec<_>>()];
        let mut rc = 10;
        compact_cols_half(&mut cols, &mut rc);
        assert_eq!(rc, 5);
        assert_eq!(cols[0], vec![0, 2, 4, 6, 8]);
    }

    #[test]
    fn preserves_fine_geomap_intervals_and_all_drives_sql() {
        let mut vars = HashMap::new();
        vars.insert("car_id".to_owned(), "2".to_owned());
        vars.insert("length_unit".to_owned(), "km".to_owned());
        vars.insert("preferred_range".to_owned(), "ideal".to_owned());
        assert_eq!(sanitize_var_value("drive_id", "ALL", false), "all");

        let geo_sql = "SELECT $__timeGroup(date, '5s') AS time, avg(latitude) AS latitude, avg(longitude) AS longitude FROM positions WHERE car_id = $car_id AND $__timeFilter(date) GROUP BY 1";
        let compiled_1y = compile_grafana_sql(
            geo_sql,
            1_700_000_000_000,
            1_731_536_000_000,
            480,
            &vars,
            &HashSet::new(),
        );
        assert!(compiled_1y.contains("date_bin('60 seconds'::interval"));
        assert!(!compiled_1y.contains("2 hours"));

        let agg_dist = compile_grafana_sql(
            drive_details_all_sql(10).unwrap(),
            1_700_000_000_000,
            1_702_592_000_000,
            480,
            &vars,
            &HashSet::new(),
        );
        assert!(agg_dist.contains("sum(distance)"));
        assert!(validate_read_only_sql(&agg_dist).is_ok());
    }

    #[test]
    fn optimizes_drive_stats_p36_and_charge_level_p2_long_span_sql() {
        let drive_stats_p36 = optimize_panel_raw_sql(
            "_7WkNSyWk",
            36,
            "A",
            365 * 86_400_000,
            "SELECT mode, time FROM original_p36",
        );
        assert!(drive_stats_p36.contains("p.drive_id IS NOT NULL"));
        assert!(drive_stats_p36.contains("p.speed::double precision"));

        let charge_lvl_p2a = optimize_panel_raw_sql(
            "WopVO_mgz",
            2,
            "A",
            365 * 86_400_000,
            "SELECT date_bin('1h', timezone('UTC', date), to_timestamp(${__from:date:seconds})), battery_level FROM positions",
        );
        assert!(charge_lvl_p2a.contains("date_bin('1h', date, TIMESTAMP '1970-01-01 00:00:00')"));
        assert!(!charge_lvl_p2a.contains("timezone('UTC', date)"));

        let charge_lvl_p2c = optimize_panel_raw_sql(
            "WopVO_mgz",
            2,
            "C",
            365 * 86_400_000,
            "SELECT concat($bucket_width, ' seconds')::INTERVAL, 86400 / $bucket_width FROM charges",
        );
        assert!(charge_lvl_p2c.contains("make_interval(secs => GREATEST($bucket_width::int, 14400))"));
        assert!(charge_lvl_p2c.contains("86400 / GREATEST($bucket_width::int, 14400)"));

        assert_eq!(parse_interval_secs("6h", 0, 365 * 86_400_000), 21600);
        assert_eq!(parse_interval_secs("auto", 0, 365 * 86_400_000), 43200);
    }

    #[test]
    fn compact_series_preserves_peaks_tails_and_null_gaps() {
        let defs_single = vec![
            ColumnDef { name: "time".to_owned(), kind: "time".to_owned() },
            ColumnDef { name: "soc".to_owned(), kind: "number".to_owned() },
        ];

        // Below or equal to target_cap (3000): 2500, 2501, 2600, 3000 remain untouched.
        for len in [2500usize, 2501, 2600, 3000] {
            let mut cols = vec![
                (0..len).map(|i| serde_json::json!(i as i64 * 1000)).collect(),
                (0..len).map(|i| serde_json::json!(if i == 116 { 95.0 } else if i + 1 == len { 25.0 } else { 60.0 })).collect(),
            ];
            let mut rc = len;
            compact_series_preserve_extrema(&mut cols, &defs_single, &mut rc, 3000);
            assert_eq!(rc, len);
            assert_eq!(cols[1][116].as_f64(), Some(95.0));
            assert_eq!(cols[1][len - 1].as_f64(), Some(25.0));
        }

        // 2600 rows compacted to 1000 keeps idx 0, peak 116 (95.0), and tail 2599 (25.0).
        let mut cols_2600 = vec![
            (0..2600).map(|i| serde_json::json!(i as i64)).collect(),
            (0..2600)
                .map(|i| serde_json::json!(if i == 116 { 95.0 } else if i == 2599 { 25.0 } else { 60.0 }))
                .collect(),
        ];
        let mut rc_2600 = 2600;
        compact_series_preserve_extrema(&mut cols_2600, &defs_single, &mut rc_2600, 1000);
        assert!(rc_2600 <= 1000);
        assert_eq!(cols_2600[0].first().and_then(|v| v.as_i64()), Some(0));
        assert_eq!(cols_2600[0].last().and_then(|v| v.as_i64()), Some(2599));
        assert_eq!(cols_2600[1].last().and_then(|v| v.as_f64()), Some(25.0));
        assert!(cols_2600[1].iter().any(|v| v.as_f64() == Some(95.0)));

        // 6001 rows, 2 numeric columns with distinct peaks and an interior null gap [2000..2100].
        let defs_multi = vec![
            ColumnDef { name: "time".to_owned(), kind: "time".to_owned() },
            ColumnDef { name: "a".to_owned(), kind: "number".to_owned() },
            ColumnDef { name: "b".to_owned(), kind: "number".to_owned() },
        ];
        let mut col_t = Vec::with_capacity(6001);
        let mut col_a = Vec::with_capacity(6001);
        let mut col_b = Vec::with_capacity(6001);
        for i in 0..6001usize {
            col_t.push(serde_json::json!(i as i64));
            if (2000..=2100).contains(&i) {
                col_a.push(Value::Null);
                col_b.push(Value::Null);
            } else {
                col_a.push(serde_json::json!(if i == 317 { 99.5 } else { 50.0 }));
                col_b.push(serde_json::json!(if i == 4777 { -42.5 } else { 10.0 }));
            }
        }
        let mut cols_multi = vec![col_t, col_a, col_b];
        let mut rc_multi = 6001;
        compact_series_preserve_extrema(&mut cols_multi, &defs_multi, &mut rc_multi, 3000);
        assert!(rc_multi <= 3000);
        assert_eq!(cols_multi[0].first().and_then(|v| v.as_i64()), Some(0));
        assert_eq!(cols_multi[0].last().and_then(|v| v.as_i64()), Some(6000));
        assert!(cols_multi[1].iter().any(|v| v.as_f64() == Some(99.5)));
        assert!(cols_multi[2].iter().any(|v| v.as_f64() == Some(-42.5)));
        assert!(cols_multi[0]
            .iter()
            .zip(cols_multi[1].iter())
            .any(|(t, a)| t.as_i64().is_some_and(|idx| (2000..=2100).contains(&(idx as usize))) && a.is_null()));

        // No numeric columns: still compacts to target_cap keeping first & last.
        let defs_str = vec![ColumnDef { name: "label".to_owned(), kind: "string".to_owned() }];
        let mut cols_str = vec![(0..4000).map(|i| serde_json::json!(format!("r{i}"))).collect()];
        let mut rc_str = 4000;
        compact_series_preserve_extrema(&mut cols_str, &defs_str, &mut rc_str, 500);
        assert!(rc_str <= 500);
        assert_eq!(cols_str[0].first().and_then(|v| v.as_str()), Some("r0"));
        assert_eq!(cols_str[0].last().and_then(|v| v.as_str()), Some("r3999"));
    }

    #[test]
    fn aux_var_preserves_valid_json_object_and_rejects_invalid_values() {
        let mut vars = HashMap::new();
        vars.insert(
            "aux".to_owned(),
            r#"{"MaxRangeNew":558.2,"RatedEfficiency":14.0,"Note":"a'b"}"#.to_owned(),
        );
        vars.insert("length_unit".to_owned(), "km".to_owned());
        let compiled = compile_grafana_sql(
            "SELECT ('$aux'::json ->> 'RatedEfficiency')::float AS efficiency_$length_unit",
            1_700_000_000_000,
            1_800_000_000_000,
            0,
            &vars,
            &HashSet::new(),
        );
        assert!(compiled.contains(r#"'{"MaxRangeNew":558.2,"Note":"a''b","RatedEfficiency":14.0}'::json"#), "unexpected compiled SQL: {compiled}");

        // Invalid JSON, arrays, primitives, and empty strings safely fall back to `{}`
        for bad in ["", "not-json", "[1,2,3]", "123", "' OR 1=1 --"] {
            assert_eq!(sanitize_var_value("aux", bad, false), "{}", "bad input: {bad}");
        }
        assert_eq!(format_tz_offset(0), "UTC");
        assert_eq!(format_tz_offset(480), "UTC-08:00");
        assert_eq!(format_tz_offset(-480), "UTC+08:00");
    }

    #[test]
    fn optimize_panel_raw_sql_uses_streaming_window_and_avoids_duplicate_predicates() {
        let mut vars = HashMap::new();
        vars.insert("car_id".to_owned(), "2".to_owned());

        for (days, expected_bucket) in [(30_i64, "/ 30"), (365_i64, "/ 180")] {
            let span_ms = days * 86_400_000;
            let rewritten = optimize_panel_raw_sql("FkUpJpQZk", 6, "A", span_ms, "SELECT 1");
            assert!(rewritten.contains("lag(drive_id) OVER (ORDER BY date ASC)"));
            assert!(rewritten.contains(expected_bucket));
            assert!(!rewritten.contains("DISTINCT ON"));
            let compiled = compile_grafana_sql(
                &rewritten,
                1_700_000_000_000,
                1_700_000_000_000 + span_ms,
                0,
                &vars,
                &HashSet::new(),
            );
            validate_read_only_sql(&compiled)
                .unwrap_or_else(|e| panic!("Trip P6 ({days}d) failed read-only check: {e}; sql={compiled}"));
        }

        let temp_p5 = "SELECT outside_temp FROM positions WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL";
        let rewritten_temp = optimize_panel_raw_sql("teslamate-temperatures", 5, "A", 86_400_000, temp_p5);
        assert_eq!(rewritten_temp.matches("ideal_battery_range_km IS NOT NULL").count(), 1);

        let trip_p42 = "SELECT $__timeGroup(date, '5s') AS time FROM positions WHERE $__timeFilter(date) AND car_id = $car_id AND ideal_battery_range_km IS NOT NULL\nGROUP BY 1";
        let rewritten_p42 = optimize_panel_raw_sql("FkUpJpQZk", 42, "A", 30 * 86_400_000, trip_p42);
        assert_eq!(rewritten_p42.matches("ideal_battery_range_km IS NOT NULL").count(), 1);
        assert!(rewritten_p42.contains("$__timeGroup(date, $__interval)"));
    }
}
