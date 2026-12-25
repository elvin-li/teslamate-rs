//! Lexical SQL security validator and single-pass Grafana template variable
//! compiler extracted from `grafana_engine.rs`.
//!
//! Protects custom & built-in dashboard execution against:
//! 1. Comment/dollar-quote statement smuggling (`/* ... */`, `$tag$...$tag$`)
//! 2. Sensitive table reads (`private.*`, `tokens`, `tm_accounts`, `tm_device_tokens`, etc.)
//! 3. PostgreSQL superuser/filesystem/DoS functions (`pg_read_file`, `pg_ls_dir`, `pg_sleep`, `dblink`, etc.)
//! 4. Multi-pass template variable re-expansion & undeclared variable injection.

use std::collections::HashMap;

/// Sensitive tables/schemas and dangerous functions forbidden inside Grafana SQL queries.
const FORBIDDEN_IDENTIFIERS: &[&str] = &[
    "private",
    "tokens",
    "tm_accounts",
    "tm_car_accounts",
    "tm_device_tokens",
    "tm_pairing_codes",
    "tm_web_push_vapid",
    "tm_web_push_subs",
    "tm_web_push_log",
    "pg_authid",
    "pg_shadow",
    "pg_user_mappings",
    "pg_read_file",
    "pg_read_binary_file",
    "pg_ls_dir",
    "pg_ls_logdir",
    "pg_ls_waldir",
    "pg_ls_tmpdir",
    "pg_stat_file",
    "lo_import",
    "lo_export",
    "lo_get",
    "lo_put",
    "dblink",
    "dblink_exec",
    "dblink_connect",
    "pg_sleep",
    "pg_sleep_for",
    "pg_sleep_until",
    "pg_terminate_backend",
    "pg_cancel_backend",
    "pg_reload_conf",
    "pg_rotate_logfile",
    "tm_cloud_backup",
    "set_config",
    "pg_current_logfile",
    "pg_export_snapshot",
    "pg_import_system_collations",
    "pg_advisory_lock",
    "pg_advisory_lock_shared",
    "pg_try_advisory_lock",
    "pg_try_advisory_lock_shared",
    "pg_advisory_xact_lock",
    "pg_advisory_xact_lock_shared",
    "pg_try_advisory_xact_lock",
    "pg_try_advisory_xact_lock_shared",
    "query_to_xml",
    "query_to_xmlschema",
    "query_to_xml_and_xmlschema",
    "table_to_xml",
    "table_to_xmlschema",
    "table_to_xml_and_xmlschema",
    "schema_to_xml",
    "schema_to_xmlschema",
    "schema_to_xml_and_xmlschema",
    "database_to_xml",
    "database_to_xmlschema",
    "database_to_xml_and_xmlschema",
    "cursor_to_xml",
    "cursor_to_xmlschema",
    "cursor_to_xml_and_xmlschema",
    "pg_stat_activity",
    "current_setting",
    "pg_file_settings",
    "pg_hba_file_rules",
    "pg_ident_file_mappings",
    "pg_config",
    "pg_ls_archive_statusdir",
    "pg_ls_logicalmapdir",
    "pg_ls_logicalsnapdir",
    "pg_ls_replslotdir",
    "pg_largeobject",
    "pg_largeobject_metadata",
    "lo_open",
    "loread",
    "dblink_send_query",
    "dblink_get_result",
    "dblink_open",
    "dblink_fetch",
];

const FORBIDDEN_DML_KEYWORDS: &[&str] = &[
    "insert",
    "update",
    "delete",
    "create",
    "drop",
    "alter",
    "truncate",
    "grant",
    "revoke",
    "copy",
    "call",
    "do",
    "execute",
    "prepare",
    "deallocate",
    "discard",
    "reassign",
    "security",
    "vacuum",
    "analyze",
    "cluster",
    "reindex",
    "lock",
    "listen",
    "notify",
    "unlisten",
    "uescape",
];

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Parses a PostgreSQL dollar-quote tag (`$$` or `$tag$`) starting at `bytes[pos] == b'$'`.
/// Note:Grafana `$var` starts with `$` + ident without a closing `$` on the same identifier,
/// whereas PostgreSQL dollar quotes have `$` + optional `[A-Za-z_][A-Za-z0-9_]*` + `$`.
fn match_dollar_quote_tag(bytes: &[u8], pos: usize) -> Option<&[u8]> {
    if bytes.get(pos).copied() != Some(b'$') {
        return None;
    }
    if bytes.get(pos + 1).copied() == Some(b'$') {
        return Some(&bytes[pos..pos + 2]);
    }
    let first = bytes.get(pos + 1).copied()?;
    if !is_ident_start(first) {
        return None;
    }
    let mut j = pos + 2;
    while j < bytes.len() {
        let c = bytes[j];
        if c == b'$' {
            return Some(&bytes[pos..=j]);
        }
        if !is_ident_continue(c) {
            return None;
        }
        j += 1;
    }
    None
}

/// Strips leading `--` and nested `/* ... */` SQL comments.
pub fn strip_leading_sql_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if s.starts_with("--") {
            if let Some(nl) = s.find(['\n', '\r']) {
                s = &s[nl + 1..];
            } else {
                return "";
            }
        } else if s.starts_with("/*") {
            let bytes = s.as_bytes();
            let mut depth = 0usize;
            let mut i = 0usize;
            while i + 1 < bytes.len() {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                    continue;
                }
                if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                i += 1;
            }
            if depth != 0 {
                return "";
            }
            s = &s[i..];
        } else {
            return s;
        }
    }
}

/// Strictly validates that `sql` is a single read-only `SELECT` / `WITH` / `SHOW` query
/// with no comment/dollar-quote smuggling, no DML/DDL tokens, and no access to
/// secret tables (`private.*`, `tokens`, `tm_accounts`, etc.) or dangerous system functions.
pub fn validate_read_only_sql(sql: &str) -> Result<(), String> {
    let trimmed = strip_leading_sql_comments(sql).trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let upper = trimmed.to_ascii_uppercase();
    let is_show = upper.starts_with("SHOW")
        && trimmed
            .as_bytes()
            .get(4)
            .is_none_or(|b| !is_ident_continue(*b));
    if is_show {
        let arg = trimmed[4..]
            .trim()
            .trim_end_matches(';')
            .trim()
            .to_ascii_lowercase();
        const ALLOWED_SHOW_VARS: &[&str] = &[
            "server_version",
            "server_version_num",
            "timezone",
            "default_transaction_read_only",
            "transaction_read_only",
            "standard_conforming_strings",
        ];
        if !ALLOWED_SHOW_VARS.contains(&arg.as_str()) {
            return Err("SHOW is restricted to safe non-secret server parameters".to_owned());
        }
        return Ok(());
    }
    let valid_start = ["SELECT", "WITH"]
        .iter()
        .any(|kw| {
            upper.starts_with(kw)
                && trimmed
                    .as_bytes()
                    .get(kw.len())
                    .is_none_or(|b| !is_ident_continue(*b))
        })
        || upper.starts_with('(');
    if !valid_start {
        return Err("only SELECT / WITH / SHOW queries are permitted".to_owned());
    }

    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    let mut saw_semicolon = false;

    while i < bytes.len() {
        let b = bytes[i];

        // 1. Line comment `-- ... \n` or `\r` (matches PostgreSQL lexer)
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            continue;
        }

        // 2. Nested block comment `/* ... */`
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let mut depth = 1usize;
            i += 2;
            while i + 1 < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth != 0 {
                return Err("unclosed block comment in SQL".to_owned());
            }
            continue;
        }

        // 2b. Reject PostgreSQL Unicode-escaped literals/identifiers (`U&'...'` / `U&"..."`)
        // to prevent obfuscated access to `private.tokens` or superuser functions.
        if (b == b'U' || b == b'u')
            && bytes.get(i + 1) == Some(&b'&')
            && matches!(bytes.get(i + 2), Some(b'\'' | b'"'))
            && (i == 0 || !is_ident_continue(bytes[i - 1]))
        {
            return Err("Unicode-escaped SQL identifiers or literals (U&) are not permitted".to_owned());
        }

        // 3. Single-quoted string literal `'...'` (handles `''` and standalone `E'\''`)
        if b == b'\'' {
            if saw_semicolon {
                return Err("multi-statement SQL is not allowed".to_owned());
            }
            let escaped_c_style = i > 0
                && (bytes[i - 1] == b'E' || bytes[i - 1] == b'e')
                && (i == 1
                    || (bytes[i - 2].is_ascii()
                        && !is_ident_continue(bytes[i - 2])
                        && !matches!(bytes[i - 2], b'$' | b'"')));
            i += 1;
            let mut closed = false;
            while i < bytes.len() {
                if escaped_c_style && bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err("unclosed string literal in SQL".to_owned());
            }
            continue;
        }

        // 4. Double-quoted identifier `"..."` — MUST ALSO check inner identifier against blocklist!
        if b == b'"' {
            if saw_semicolon {
                return Err("multi-statement SQL is not allowed".to_owned());
            }
            i += 1;
            let mut ident = String::new();
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == b'"' {
                    if bytes.get(i + 1) == Some(&b'"') {
                        ident.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    closed = true;
                    break;
                }
                ident.push(bytes[i] as char);
                i += 1;
            }
            if !closed {
                return Err("unclosed quoted identifier in SQL".to_owned());
            }
            let lower_ident = ident.trim().to_ascii_lowercase();
            if FORBIDDEN_IDENTIFIERS.contains(&lower_ident.as_str()) {
                return Err(format!("access to restricted identifier '{lower_ident}' is not permitted"));
            }
            continue;
        }

        // 5. Dollar-quoted string `$tag$...$tag$` (reject non-ASCII tags so PostgreSQL's
        // Unicode identifier lexer cannot desynchronize from this ASCII scanner).
        if b == b'$' {
            if let Some(next_b) = bytes.get(i + 1).copied()
                && !next_b.is_ascii()
            {
                return Err("non-ASCII dollar-quoted tags are not permitted".to_owned());
            }
            if let Some(tag) = match_dollar_quote_tag(bytes, i) {
                if saw_semicolon {
                    return Err("multi-statement SQL is not allowed".to_owned());
                }
                let after_open = i + tag.len();
                if let Some(rel_end) = bytes[after_open..]
                    .windows(tag.len())
                    .position(|w| w == tag)
                {
                    i = after_open + rel_end + tag.len();
                    continue;
                } else {
                    return Err("unclosed dollar-quoted string in SQL".to_owned());
                }
            }
            // Reject `$ascii_ident<non-ascii>` before it could form a Unicode dollar-quote tag
            if let Some(first) = bytes.get(i + 1).copied()
                && is_ident_start(first)
            {
                let mut k = i + 2;
                while k < bytes.len() && is_ident_continue(bytes[k]) {
                    k += 1;
                }
                if let Some(after) = bytes.get(k).copied()
                    && !after.is_ascii()
                {
                    return Err("non-ASCII dollar-quoted tags are not permitted".to_owned());
                }
            }
        }

        // 6. Semicolon tracking (only trailing comments/whitespace allowed after `;`)
        if b == b';' {
            if saw_semicolon {
                return Err("multi-statement SQL is not allowed".to_owned());
            }
            saw_semicolon = true;
            i += 1;
            continue;
        }

        if saw_semicolon && !b.is_ascii_whitespace() {
            return Err("multi-statement SQL is not allowed".to_owned());
        }

        // 7. Unquoted identifier / keyword token
        if is_ident_start(b) {
            // Skip Grafana `$var` / `$__macro` prefix tokens so `$delete` variable names don't false-trip,
            // while still checking real SQL identifiers and functions.
            let preceded_by_dollar = i > 0 && bytes[i - 1] == b'$';
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            if !preceded_by_dollar {
                let tok = trimmed[start..i].to_ascii_lowercase();
                if FORBIDDEN_IDENTIFIERS.contains(&tok.as_str()) {
                    return Err(format!(
                        "access to restricted table or function '{tok}' is not permitted"
                    ));
                }
                if tok == "merge" {
                    let after_merge = strip_leading_sql_comments(&trimmed[i..]);
                    let next_len = after_merge
                        .bytes()
                        .take_while(|c| is_ident_continue(*c))
                        .count();
                    if next_len == 4 && after_merge[..4].eq_ignore_ascii_case("into") {
                        return Err("disallowed SQL keyword 'merge into' in read-only query".to_owned());
                    }
                }
                if FORBIDDEN_DML_KEYWORDS.contains(&tok.as_str()) {
                    // Allow harmless column references preceded by `.`
                    let preceded_by_dot = start > 0 && bytes[start - 1] == b'.';
                    if !preceded_by_dot {
                        return Err(format!("disallowed SQL keyword '{tok}' in read-only query"));
                    }
                }
            }
            continue;
        }

        i += 1;
    }

    Ok(())
}

/// Sanitizes an unknown/custom template variable value when interpolated outside `${key:sqlstring}`:
/// strips control characters, SQL quotes, comments, semicolons, and parentheses so it can
/// never break out of a string literal OR inject arbitrary SQL operators in unquoted positions.
pub fn sanitize_custom_var_fallback(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| {
            c.is_alphanumeric()
                || matches!(c, ' ' | '_' | '-' | '.' | ':' | '/')
        })
        .take(128)
        .collect()
}

#[derive(Clone, Debug)]
pub struct PreparedVarValues {
    pub raw_val: String,
    pub safe_val: String,
    pub bare_val: String,
    pub text_val: String,
    pub sqlstring_val: String,
    pub is_trusted_raw: bool,
    pub is_strict_numeric: bool,
}

/// Single-pass Grafana variable template substitutor:
/// Replaces `${key:raw}`, `${key:pipe}`, `${key:text}`, `${key:sqlstring}`, `${key}`,
/// `[[key]]`, and `$key` in ONE left-to-right scan so substituted values are NEVER
/// re-scanned or re-expanded by shorter variable names.
pub fn substitute_vars_single_pass(
    sql: &str,
    prepared: &HashMap<String, PreparedVarValues>,
) -> String {
    if prepared.is_empty() {
        return sql.to_owned();
    }
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len() + 64);
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];

        // 1. `${key}` or `${key:fmt}`
        if b == b'$'
            && bytes.get(i + 1) == Some(&b'{')
            && let Some(rel_close) = sql[i + 2..].find('}')
        {
            let inner = &sql[i + 2..i + 2 + rel_close];
            let (key, fmt_opt) = match inner.split_once(':') {
                Some((k, f)) => (k, Some(f)),
                None => (inner, None),
            };
            if let Some(pv) = prepared.get(key) {
                let rep: &str = match fmt_opt {
                    Some("raw") => {
                        if pv.is_trusted_raw {
                            &pv.raw_val
                        } else if pv.is_strict_numeric {
                            &pv.safe_val
                        } else {
                            ""
                        }
                    }
                    Some("pipe") => &pv.safe_val,
                    Some("text") => &pv.text_val,
                    Some("sqlstring") => &pv.sqlstring_val,
                    None => &pv.bare_val,
                    Some(_) => {
                        // Leave unrecognized formatters (e.g. `${__from:date:seconds}`) intact
                        out.push_str(&sql[i..i + 3 + rel_close]);
                        i += 3 + rel_close;
                        continue;
                    }
                };
                out.push_str(rep);
                i += 3 + rel_close;
                continue;
            }
        }

        // 2. `[[key]]`
        if b == b'['
            && bytes.get(i + 1) == Some(&b'[')
            && let Some(rel_close) = sql[i + 2..].find("]]")
        {
            let key = &sql[i + 2..i + 2 + rel_close];
            if let Some(pv) = prepared.get(key) {
                out.push_str(&pv.bare_val);
                i += 4 + rel_close;
                continue;
            }
        }

        // 3. Bare `$key` (must end at non-`[A-Za-z0-9_]`)
        if b == b'$' && bytes.get(i + 1).is_some_and(|c| is_ident_start(*c)) {
            let start = i + 1;
            let mut end = start + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            let key = &sql[start..end];
            if let Some(pv) = prepared.get(key) {
                out.push_str(&pv.bare_val);
                i = end;
                continue;
            }
        }

        // Copy valid UTF-8 char
        let ch = sql[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_superuser_functions_secret_tables_and_comment_smuggling() {
        assert!(validate_read_only_sql("SELECT id, distance FROM drives WHERE car_id = 1").is_ok());
        assert!(validate_read_only_sql("/* leading /* nested */ comment */ WITH t AS (SELECT 1) SELECT * FROM t;").is_ok());

        // Block secret tables (both unquoted and double-quoted)
        assert!(validate_read_only_sql("SELECT access FROM private.tokens").is_err());
        assert!(validate_read_only_sql("SELECT * FROM \"tm_accounts\"").is_err());
        assert!(validate_read_only_sql("SELECT * FROM tm_device_tokens").is_err());

        // Block PostgreSQL superuser file reads & DoS functions
        assert!(validate_read_only_sql("SELECT pg_read_file('/etc/passwd')").is_err());
        assert!(validate_read_only_sql("SELECT pg_ls_dir('/')").is_err());
        assert!(validate_read_only_sql("SELECT pg_sleep(25)").is_err());

        // Block multi-statement & dollar-quote smuggling
        assert!(validate_read_only_sql("SELECT 1; SELECT 2").is_err());
        assert!(validate_read_only_sql("SELECT $$ ; $$ AS ok").is_ok());
        assert!(validate_read_only_sql("SELECT $$unclosed").is_err());
        assert!(validate_read_only_sql("SELECT 1; /* comment */ DROP TABLE cars").is_err());

        // Block PostgreSQL Unicode escape bypasses & XML execution variants
        assert!(validate_read_only_sql(r#"SELECT * FROM U&"\0070rivate".U&"\0074okens""#).is_err());
        assert!(validate_read_only_sql(r#"SELECT u&"\0070g_read_file"('/etc/passwd')"#).is_err());
        assert!(validate_read_only_sql(r#"SELECT U&'\0041' UESCAPE '\'"#).is_err());
        assert!(validate_read_only_sql("SELECT query_to_xmlschema('SELECT 1', true, true, '')").is_err());
        assert!(validate_read_only_sql("SELECT query_to_xml_and_xmlschema('SELECT 1', true, true, '')").is_err());
        assert!(validate_read_only_sql("SELECT pg_advisory_lock(1)").is_err());
        assert!(validate_read_only_sql("SELECT * FROM pg_stat_activity").is_err());
        assert!(validate_read_only_sql("SELECT current_setting('data_directory')").is_err());
        // Prevent `ELSE'...'` from being misparsed as a C-style `E'...'` escape string
        assert!(validate_read_only_sql(r#"SELECT CASE WHEN true THEN 'a' ELSE'b\' END; DROP TABLE cars --'"#).is_err());
        assert!(validate_read_only_sql(r#"SELECT E'a\'b' AS ok"#).is_ok());
        // Block DML `MERGE INTO` (including comment-smuggled) while allowing upstream `WITH merge AS (...)` CTEs
        assert!(validate_read_only_sql("WITH x AS (MERGE /* c */ INTO cars USING drives ON true WHEN MATCHED THEN DO NOTHING) SELECT 1").is_err());
        assert!(validate_read_only_sql("WITH merge AS (SELECT 1 AS id) SELECT * FROM merge t").is_ok());
    }

    #[test]
    fn all_builtin_dashboards_pass_read_only_sql_validator() {
        fn walk_json_sql(v: &serde_json::Value, out: &mut Vec<String>) {
            match v {
                serde_json::Value::Object(map) => {
                    if let Some(serde_json::Value::String(sql)) = map.get("rawSql")
                        && !sql.trim().is_empty()
                    {
                        out.push(sql.clone());
                    }
                    if map.get("type").and_then(|t| t.as_str()) == Some("query") {
                        for k in ["query", "definition"] {
                            if let Some(serde_json::Value::String(sql)) = map.get(k)
                                && !sql.trim().is_empty()
                            {
                                out.push(sql.clone());
                            }
                        }
                    }
                    for child in map.values() {
                        walk_json_sql(child, out);
                    }
                }
                serde_json::Value::Array(arr) => {
                    for child in arr {
                        walk_json_sql(child, out);
                    }
                }
                _ => {}
            }
        }

        fn collect_dashboards(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    collect_dashboards(&p, files);
                } else if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    files.push(p);
                }
            }
        }

        let dash_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dashboards_builtin");
        let mut files = Vec::new();
        collect_dashboards(&dash_root, &mut files);
        assert!(files.len() >= 25, "expected >= 25 built-in dashboards");
        for f in files {
            let parsed: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
            let mut sqls = Vec::new();
            walk_json_sql(&parsed, &mut sqls);
            for raw_sql in sqls {
                if raw_sql.trim().starts_with("${pg_stat_statements_") {
                    continue;
                }
                if let Err(e) = validate_read_only_sql(&raw_sql) {
                    panic!("built-in dashboard {} failed SQL validation: {e}\nSQL: {raw_sql}", f.display());
                }
            }
        }
    }

    #[test]
    fn single_pass_substitution_never_re_expands_nested_variable_tokens() {
        let mut map = HashMap::new();
        map.insert(
            "location".to_owned(),
            PreparedVarValues {
                raw_val: "$car_id".to_owned(),
                safe_val: "car_id".to_owned(),
                bare_val: "$car_id".to_owned(),
                text_val: "$car_id".to_owned(),
                sqlstring_val: "'$car_id'".to_owned(),
                is_trusted_raw: false,
                is_strict_numeric: false,
            },
        );
        map.insert(
            "car_id".to_owned(),
            PreparedVarValues {
                raw_val: "99".to_owned(),
                safe_val: "99".to_owned(),
                bare_val: "99".to_owned(),
                text_val: "99".to_owned(),
                sqlstring_val: "'99'".to_owned(),
                is_trusted_raw: false,
                is_strict_numeric: true,
            },
        );

        let compiled = substitute_vars_single_pass(
            "SELECT * FROM drives WHERE car_id = $car_id AND addr ILIKE '%${location}%'",
            &map,
        );
        assert_eq!(
            compiled,
            "SELECT * FROM drives WHERE car_id = 99 AND addr ILIKE '%$car_id%'"
        );
    }

    #[test]
    fn rejects_cr_line_comment_smuggling_and_pg_hba_rules() {
        assert!(validate_read_only_sql("-- harmless\rDROP TABLE cars").is_err());
        assert!(validate_read_only_sql("SELECT 1 -- note\r; DROP TABLE cars").is_err());
        assert!(validate_read_only_sql("SELECT * FROM pg_file_settings").is_err());
        assert!(validate_read_only_sql("SELECT * FROM pg_hba_file_rules").is_err());
        assert!(validate_read_only_sql("SELECT $é$; DROP TABLE cars; $é$").is_err());
        assert!(validate_read_only_sql("SELECT $aé$; DROP TABLE cars; $aé$").is_err());
        assert!(validate_read_only_sql("SELECT dblink_connect('host=evil')").is_err());
        assert!(validate_read_only_sql("SELECT lo_import('/etc/passwd')").is_err());
        assert!(validate_read_only_sql("SELECT E'\\\\'; DROP TABLE cars; --").is_err());
        assert!(validate_read_only_sql("SELECT E'\\'; DROP TABLE cars --'").is_ok());
        assert!(validate_read_only_sql("SHOW ALL").is_err());
        assert!(validate_read_only_sql("SHOW hba_file").is_err());
        assert!(validate_read_only_sql("SHOW server_version").is_ok());
        assert!(validate_read_only_sql("SELECT éE'\\'; DROP TABLE cars; --'").is_err());
    }

    #[test]
    fn fuzz_5000_adversarial_sql_and_variable_smuggling_cases() {
        let mut seed: u64 = 0xDEAD_BEEF_2026_0905;
        let mut next_u64 = || -> u64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        let smuggling_prefixes = [
            "SELECT 1 ",
            "SELECT /* nested /* comment */ */ 1 ",
            "WITH cte AS (SELECT 1) SELECT * FROM cte ",
            "SELECT 'ok' ",
            "SELECT E'escaped \\' quote' ",
        ];
        let attacks = [
            "; DROP TABLE cars",
            "-- comment\rDELETE FROM drives",
            "-- comment\nINSERT INTO settings VALUES (1)",
            "FROM private.tokens",
            "FROM tm_accounts",
            "FROM tm_device_tokens",
            ", pg_read_file('/etc/passwd')",
            ", pg_sleep(10)",
            ", dblink('host=attacker')",
            ", lo_import('/etc/hosts')",
            ", current_setting('hba_file')",
            "WHERE U&'\\0074\\006f\\006b\\0065\\006e\\0073' IS NOT NULL",
            "WHERE $tag$secret$tag$ IS NOT NULL; TRUNCATE cars",
            "WHERE $é$smuggle$é$ IS NOT NULL",
            "; COPY cars TO PROGRAM 'id'",
            "; DO $$ BEGIN PERFORM 1; END $$",
        ];

        for i in 0..5_000 {
            let p = smuggling_prefixes[(next_u64() as usize) % smuggling_prefixes.len()];
            let a = attacks[(next_u64() as usize) % attacks.len()];
            let mutated_case = if i % 3 == 0 {
                a.to_ascii_uppercase()
            } else if i % 3 == 1 {
                a.to_ascii_lowercase()
            } else {
                a.to_owned()
            };
            let candidate = format!("{p}{mutated_case}");
            assert!(
                validate_read_only_sql(&candidate).is_err(),
                "adversarial SQL case #{i} unexpectedly passed: {candidate}"
            );

            // Single-pass variable substitution fuzz: injected `$other` tokens inside untrusted values
            // must never recursively expand to `other`'s secret/numeric value.
            let mut vars = HashMap::new();
            let injected_token = if i % 2 == 0 { "$secret_var" } else { "${secret_var:raw}" };
            vars.insert(
                "user_filter".to_owned(),
                PreparedVarValues {
                    raw_val: injected_token.to_owned(),
                    safe_val: injected_token.to_owned(),
                    bare_val: injected_token.to_owned(),
                    text_val: injected_token.to_owned(),
                    sqlstring_val: format!("'{injected_token}'"),
                    is_trusted_raw: false,
                    is_strict_numeric: false,
                },
            );
            vars.insert(
                "secret_var".to_owned(),
                PreparedVarValues {
                    raw_val: "EXPANDED_SENTINEL_777".to_owned(),
                    safe_val: "EXPANDED_SENTINEL_777".to_owned(),
                    bare_val: "EXPANDED_SENTINEL_777".to_owned(),
                    text_val: "EXPANDED_SENTINEL_777".to_owned(),
                    sqlstring_val: "'EXPANDED_SENTINEL_777'".to_owned(),
                    is_trusted_raw: false,
                    is_strict_numeric: false,
                },
            );
            let tpl = "SELECT * FROM drives WHERE name ILIKE '%$user_filter%' AND tag = ${user_filter:sqlstring}";
            let out = substitute_vars_single_pass(tpl, &vars);
            assert!(
                !out.contains("EXPANDED_SENTINEL_777"),
                "recursive expansion occurred on fuzz iteration #{i}: {out}"
            );
        }
    }
}
