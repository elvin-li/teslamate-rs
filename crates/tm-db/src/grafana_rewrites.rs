//! Panel-specific read-only SQL performance & correctness rewrites for built-in
//! TeslaMate Grafana dashboards.
//!
//! Extracted from `grafana_engine.rs` to keep SQL query plan optimizations
//! isolated, testable, and easy to audit against `validate_read_only_sql`.

use std::borrow::Cow;

const DAY_MS: i64 = 86_400_000;

/// Replaces `needle` with `replacement` even if ASCII whitespace runs (`' '`, `'\t'`, `'\r'`, `'\n'`)
/// in `sql` differ from `needle` (e.g. after upstream Grafana JSON formatting updates).
fn replace_ws_flexible(sql: &str, needle: &str, replacement: &str) -> String {
    if sql.contains(needle) {
        return sql.replace(needle, replacement);
    }
    let tokens: Vec<&str> = needle.split_ascii_whitespace().collect();
    if tokens.is_empty() {
        return sql.to_owned();
    }
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len() + replacement.len());
    let mut last_copied = 0usize;
    let mut pos = 0usize;
    let first = tokens[0];
    while let Some(rel) = sql[pos..].find(first) {
        let match_start = pos + rel;
        let mut cursor = match_start + first.len();
        let mut ok = true;
        for tok in &tokens[1..] {
            let ws_start = cursor;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor == ws_start || !sql[cursor..].starts_with(tok) {
                ok = false;
                break;
            }
            cursor += tok.len();
        }
        if ok {
            out.push_str(&sql[last_copied..match_start]);
            out.push_str(replacement);
            last_copied = cursor;
            pos = cursor;
        } else {
            pos = match_start + first.len();
        }
    }
    if last_copied == 0 {
        return sql.to_owned();
    }
    out.push_str(&sql[last_copied..]);
    out
}

/// Rewrites known heavy built-in dashboard SQL queries into index-friendly,
/// bounded-granularity equivalents while preserving exact output column names,
/// types, and semantics.
pub fn optimize_panel_raw_sql<'a>(
    uid: &str,
    panel_id: i64,
    ref_id: &str,
    span_ms: i64,
    raw_sql: &'a str,
) -> Cow<'a, str> {
    // Drive Stats (`_7WkNSyWk`) Panel 36: single-pass window scan instead of self-join.
    if uid == "_7WkNSyWk" && panel_id == 36 && ref_id == "A" {
        return Cow::Borrowed(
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

    // Charge Level (`WopVO_mgz`) Panel 2:
    // - Target A: avoid `timezone('UTC', date)` wrapper on >=14d spans.
    // - Target C: scale moving-quantile bucket floor to 6h (21600s) on >=180d and 4h (14400s)
    //   on 90..180d (both exact divisors of 86400s), cutting O(N * W log W) work quadratically.
    if uid == "WopVO_mgz" && panel_id == 2 {
        if ref_id == "A" && span_ms >= 14 * DAY_MS {
            return Cow::Owned(
                raw_sql
                    .replace("timezone('UTC', date)", "date")
                    .replace(
                        "to_timestamp(${__from:date:seconds})",
                        "TIMESTAMP '1970-01-01 00:00:00'",
                    ),
            );
        }
        if ref_id == "C" && span_ms >= 90 * DAY_MS {
            let min_bucket = if span_ms >= 180 * DAY_MS { 21600 } else { 14400 };
            return Cow::Owned(
                raw_sql
                    .replace(
                        "concat($bucket_width, ' seconds')::INTERVAL",
                        &format!("make_interval(secs => GREATEST($bucket_width::int, {min_bucket}))"),
                    )
                    .replace(
                        "86400 / $bucket_width",
                        &format!("86400 / GREATEST($bucket_width::int, {min_bucket})"),
                    ),
            );
        }
    }

    // Temperatures (`teslamate-temperatures`):
    // - Ensure partial index predicate `ideal_battery_range_km IS NOT NULL` on P5 & P8.
    // - Coarsen 15m (900s) bins on >=90d spans for P3 (to 3600s, scaling coverage factor)
    //   and on >=180d spans for P8 (to 1800s = 48 bins/day, halving daily percentile tuplesorts).
    if uid == "teslamate-temperatures" {
        if panel_id == 3 && ref_id == "A" && span_ms >= 90 * DAY_MS {
            return Cow::Owned(
                raw_sql
                    .replace("/ 900) * 900", "/ 3600) * 3600")
                    .replace("* 900 * 100.0", "* 3600 * 100.0"),
            );
        }
        if panel_id == 5 && !raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
            return Cow::Owned(replace_ws_flexible(
                raw_sql,
                "WHERE car_id = $car_id",
                "WHERE car_id = $car_id\n  AND ideal_battery_range_km IS NOT NULL",
            ));
        }
        if panel_id == 8 {
            let mut sql = if raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
                raw_sql.to_owned()
            } else {
                replace_ws_flexible(
                    raw_sql,
                    "WHERE car_id = $car_id AND outside_temp IS NOT NULL",
                    "WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND outside_temp IS NOT NULL",
                )
            };
            if span_ms >= 180 * DAY_MS {
                sql = sql
                    .replace("/ 900) * 900", "/ 1800) * 1800")
                    .replace("* 100 / 96", "* 100 / 48");
            }
            return Cow::Owned(sql);
        }
    }

    // Trip (`FkUpJpQZk`):
    // - P42: ensure partial index predicate + re-aggregate `positions UNION ALL charges`
    //   by outer bucket timestamp so duplicate timestamps never occur.
    // - P6: single `WINDOW w AS (ORDER BY date ASC)` pass + 5-decimal GPS rounding (~1.1m)
    //   + adaptive stride (300s on >=180d, 180s on 90..180d, 30s on 14..90d).
    // - P8: 2h buckets on >=180d (<=2,190 rows, zero Rust re-compaction), 1h on 90..180d, 15m on 14..90d.
    if uid == "FkUpJpQZk" {
        if panel_id == 42 {
            let mut sql = if raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
                raw_sql.to_owned()
            } else {
                replace_ws_flexible(
                    raw_sql,
                    "AND car_id = $car_id GROUP BY",
                    "AND car_id = $car_id AND ideal_battery_range_km IS NOT NULL\nGROUP BY",
                )
            };
            if span_ms >= 14 * DAY_MS {
                sql = sql.replace("$__timeGroup(date, '5s')", "$__timeGroup(date, $__interval)");
                if sql.contains("UNION ALL") && !sql.trim_start().starts_with("SELECT time,") {
                    return Cow::Borrowed(
                        "SELECT time, \
                                ROUND(avg(battery_level)::numeric, 2)::float8 AS battery_level, \
                                ROUND(avg(range_${preferred_range}_${length_unit})::numeric, 2)::float8 AS range_${preferred_range}_${length_unit} \
                         FROM ( \
                             SELECT $__timeGroup(date, $__interval) AS time, \
                                    avg(battery_level) AS battery_level, \
                                    convert_km(avg(${preferred_range}_battery_range_km), '$length_unit') AS range_${preferred_range}_${length_unit} \
                             FROM positions \
                             WHERE date BETWEEN ($__timeFrom()::timestamp - interval '1 day') AND ($__timeTo()::timestamp + interval '1 day') \
                               AND car_id = $car_id AND ideal_battery_range_km IS NOT NULL \
                             GROUP BY 1 \
                             UNION ALL \
                             SELECT $__timeGroup(date, $__interval) AS time, \
                                    avg(battery_level) AS battery_level, \
                                    convert_km(avg(${preferred_range}_battery_range_km), '$length_unit') AS range_${preferred_range}_${length_unit} \
                             FROM charges c \
                             LEFT JOIN charging_processes p ON c.charging_process_id = p.id \
                             WHERE date BETWEEN ($__timeFrom()::timestamp - interval '1 day') AND ($__timeTo()::timestamp + interval '1 day') \
                               AND p.car_id = $car_id \
                             GROUP BY 1 \
                         ) u \
                         GROUP BY 1 \
                         ORDER BY 1 ASC",
                    );
                }
            }
            return Cow::Owned(sql);
        }
        if span_ms >= 14 * DAY_MS {
            if panel_id == 6 && ref_id == "A" {
                let stride_secs = if span_ms >= 180 * DAY_MS {
                    300
                } else if span_ms >= 90 * DAY_MS {
                    180
                } else {
                    30
                };
                return Cow::Owned(format!(
                    "SELECT time, drive_id, \
                            ROUND(latitude::numeric, 5)::float8 AS latitude, \
                            ROUND(longitude::numeric, 5)::float8 AS longitude \
                     FROM ( \
                         SELECT date AS time, \
                                drive_id, \
                                latitude, \
                                longitude, \
                                drive_id IS DISTINCT FROM lag(drive_id) OVER w \
                                  OR floor(extract(epoch FROM date) / {stride_secs}) \
                                       IS DISTINCT FROM floor(extract(epoch FROM lag(date) OVER w) / {stride_secs}) \
                                  AS keep_pt \
                         FROM positions \
                         WHERE car_id = $car_id \
                           AND ideal_battery_range_km IS NOT NULL \
                           AND drive_id IS NOT NULL \
                           AND latitude IS NOT NULL \
                           AND longitude IS NOT NULL \
                           AND $__timeFilter(date) \
                         WINDOW w AS (ORDER BY date ASC) \
                     ) s \
                     WHERE keep_pt \
                     ORDER BY time ASC"
                ));
            }
            if panel_id == 8 && ref_id == "A" {
                let iv = if span_ms >= 180 * DAY_MS {
                    "2h"
                } else if span_ms >= 90 * DAY_MS {
                    "1h"
                } else {
                    "15m"
                };
                return Cow::Owned(format!(
                    "SELECT $__timeGroup(date, '{iv}') AS time, \
                        ROUND(convert_m(avg(elevation), '$alternative_length_unit')) AS elevation_${{alternative_length_unit}} \
                     FROM positions \
                     WHERE car_id = $car_id \
                       AND ideal_battery_range_km IS NOT NULL \
                       AND elevation IS NOT NULL \
                       AND $__timeFilter(date) \
                     GROUP BY 1 \
                     ORDER BY 1 ASC"
                ));
            }
        }
    }

    // Visited (`RG_DxSmgk`) Panel 10 Target Positions/A (GPS heatmap/track points):
    // Coarsen 1-minute grouping on multi-week/yearly spans and quantize lat/lon to 5 decimals.
    if uid == "RG_DxSmgk" && panel_id == 10 && matches!(ref_id, "A" | "Positions") && span_ms >= 14 * DAY_MS {
        let bucket_secs = if span_ms >= 180 * DAY_MS {
            1800
        } else if span_ms >= 90 * DAY_MS {
            900
        } else {
            300
        };
        return Cow::Owned(format!(
            "SELECT \
               to_timestamp(floor(extract(epoch FROM date) / {bucket_secs}) * {bucket_secs}) AS time, \
               ROUND(avg(latitude)::numeric, 5)::float8 AS latitude, \
               ROUND(avg(longitude)::numeric, 5)::float8 AS longitude \
             FROM positions \
             WHERE car_id = $car_id AND $__timeFilter(date) AND ideal_battery_range_km IS NOT NULL \
             GROUP BY 1 \
             ORDER BY 1"
        ));
    }

    // Overview (`kOuP_Fggz`): partial index & interval coarsening.
    if uid == "kOuP_Fggz" {
        if panel_id == 22 && !raw_sql.contains("ideal_battery_range_km IS NOT NULL") {
            let step1 = replace_ws_flexible(
                raw_sql,
                "FROM positions, charge_dates WHERE car_id = $car_id",
                "FROM positions, charge_dates\n\tWHERE\n\t\tcar_id = $car_id\n\t\tAND ideal_battery_range_km IS NOT NULL",
            );
            return Cow::Owned(replace_ws_flexible(
                &step1,
                "FROM positions WHERE car_id = $car_id",
                "FROM positions\n  WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL",
            ));
        }
        if span_ms >= 14 * DAY_MS {
            if panel_id == 13 && ref_id == "A" {
                return Cow::Borrowed(
                    "SELECT $__timeGroupAlias(date, $__interval, NULL), avg(battery_level) AS \"SOC\" \
                    FROM ( \
                        SELECT battery_level, date FROM positions WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND $__timeFilter(date) \
                        UNION ALL \
                        SELECT battery_level, date FROM charges c JOIN charging_processes p ON p.id = c.charging_process_id WHERE $__timeFilter(date) AND p.car_id = $car_id \
                    ) AS data GROUP BY 1 ORDER BY 1 ASC",
                );
            }
            if panel_id == 15 && ref_id == "B" {
                return Cow::Borrowed(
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
                return Cow::Borrowed(
                    "SELECT $__timeGroupAlias(date, $__interval, NULL), \
                    avg(CASE WHEN c.fast_charger_present IS NOT TRUE THEN c.charger_voltage END) AS \"AC Input Voltage [V]\" \
                    FROM charges c JOIN charging_processes p ON p.id = c.charging_process_id \
                    WHERE $__timeFilter(date) AND p.car_id = $car_id GROUP BY 1 ORDER BY 1 ASC",
                );
            }
        }
    }

    // Drive Details (`zm7wN6Zgz`, single-drive path; `drive_id=all` uses `execute_drive_details_all_fast`):
    // Inject `AND drive_id = $drive_id` so panels P4, P6, P8, P20, P32, P39 hit
    // `positions_drive_id_date_btree_idx (drive_id, date, id)` directly instead of BRIN heap scans.
    if uid == "zm7wN6Zgz"
        && matches!(panel_id, 4 | 6 | 8 | 20 | 32 | 39)
        && !raw_sql.contains("drive_id")
    {
        return Cow::Owned(replace_ws_flexible(
            raw_sql,
            "FROM positions WHERE car_id = $car_id",
            "FROM positions WHERE car_id = $car_id AND drive_id = $drive_id",
        ));
    }

    Cow::Borrowed(raw_sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grafana_engine::compile_grafana_sql;
    use crate::grafana_security::validate_read_only_sql;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn rewrites_trip_p6_p8_p42_and_passes_readonly_validator() {
        let mut vars = HashMap::new();
        vars.insert("car_id".to_owned(), "2".to_owned());
        vars.insert("alternative_length_unit".to_owned(), "m".to_owned());
        vars.insert("preferred_range".to_owned(), "ideal".to_owned());
        vars.insert("length_unit".to_owned(), "km".to_owned());

        for (days, expected_bucket, expected_iv) in [
            (30_i64, "/ 30", "'15m'"),
            (120_i64, "/ 180", "'1h'"),
            (365_i64, "/ 300", "'2h'"),
        ] {
            let span_ms = days * DAY_MS;
            let p6 = optimize_panel_raw_sql("FkUpJpQZk", 6, "A", span_ms, "SELECT 1");
            assert!(p6.contains("WINDOW w AS (ORDER BY date ASC)"));
            assert!(p6.contains("lag(drive_id) OVER w"));
            assert!(p6.contains(expected_bucket));
            assert!(p6.contains("ROUND(latitude::numeric, 5)::float8"));
            let compiled_p6 = compile_grafana_sql(
                &p6,
                1_700_000_000_000,
                1_700_000_000_000 + span_ms,
                0,
                &vars,
                &HashSet::new(),
            );
            validate_read_only_sql(&compiled_p6).expect("Trip P6 compiled SQL must be read-only");

            let p8 = optimize_panel_raw_sql("FkUpJpQZk", 8, "A", span_ms, "SELECT 1");
            assert!(p8.contains(expected_iv));
            let compiled_p8 = compile_grafana_sql(
                &p8,
                1_700_000_000_000,
                1_700_000_000_000 + span_ms,
                0,
                &vars,
                &HashSet::new(),
            );
            validate_read_only_sql(&compiled_p8).expect("Trip P8 compiled SQL must be read-only");
        }

        let raw_p42 = "(SELECT $__timeGroup(date, '5s'), avg(battery_level) as battery_level, convert_km(avg(${preferred_range}_battery_range_km), '$length_unit') as range_${preferred_range}_${length_unit} FROM positions WHERE car_id = $car_id\nGROUP BY 1) UNION ALL (SELECT $__timeGroup(date, '5s'), avg(battery_level) as battery_level, convert_km(avg(${preferred_range}_battery_range_km), '$length_unit') as range_${preferred_range}_${length_unit} FROM charges c LEFT JOIN charging_processes p ON c.charging_process_id = p.id WHERE p.car_id = $car_id GROUP BY 1) ORDER BY 1";
        let p42 = optimize_panel_raw_sql("FkUpJpQZk", 42, "A", 365 * DAY_MS, raw_p42);
        assert!(p42.starts_with("SELECT time,"));
        assert!(p42.contains("GROUP BY 1 ORDER BY 1 ASC"));
        let compiled_p42 = compile_grafana_sql(
            &p42,
            1_700_000_000_000,
            1_700_000_000_000 + 365 * DAY_MS,
            0,
            &vars,
            &HashSet::new(),
        );
        validate_read_only_sql(&compiled_p42).expect("Trip P42 outer aggregation must be read-only");
    }

    #[test]
    fn rewrites_visited_p10_and_temperatures_p3_p8_coherently() {
        let mut vars = HashMap::new();
        vars.insert("car_id".to_owned(), "1".to_owned());
        vars.insert("temp_unit".to_owned(), "C".to_owned());

        let v10 = optimize_panel_raw_sql("RG_DxSmgk", 10, "Positions", 365 * DAY_MS, "SELECT 1");
        assert!(v10.contains("/ 1800) * 1800"));
        let compiled_v10 = compile_grafana_sql(
            &v10,
            1_700_000_000_000,
            1_700_000_000_000 + 365 * DAY_MS,
            0,
            &vars,
            &HashSet::new(),
        );
        validate_read_only_sql(&compiled_v10).expect("Visited P10 rewrite must be read-only");

        let temp_p3 = "SELECT to_timestamp(floor(extract(epoch FROM date) / 900) * 900) AS bin, count(avg_outside) * 900 * 100.0 FROM positions";
        let rw_p3 = optimize_panel_raw_sql("teslamate-temperatures", 3, "A", 365 * DAY_MS, temp_p3);
        assert!(rw_p3.contains("/ 3600) * 3600"));
        assert!(rw_p3.contains("* 3600 * 100.0"));

        // Whitespace/CRLF/tab resilience on partial-index predicate injection
        let temp_p5_crlf = "SELECT date FROM positions\r\nWHERE\tcar_id   =  $car_id\r\nORDER BY date";
        let rw_p5 = optimize_panel_raw_sql("teslamate-temperatures", 5, "A", DAY_MS, temp_p5_crlf);
        assert!(rw_p5.contains("ideal_battery_range_km IS NOT NULL"));

        let ov_p22_reformatted = "SELECT * FROM positions, charge_dates\r\n  WHERE   car_id = $car_id UNION ALL SELECT * FROM positions WHERE\tcar_id = $car_id";
        let rw_p22 = optimize_panel_raw_sql("kOuP_Fggz", 22, "A", DAY_MS, ov_p22_reformatted);
        assert_eq!(rw_p22.matches("ideal_battery_range_km IS NOT NULL").count(), 2);

        let dd_p39 = "SELECT speed FROM\n\tpositions\nWHERE\n car_id = $car_id AND $__timeFilter(date) ORDER BY date ASC";
        let rw_dd = optimize_panel_raw_sql("zm7wN6Zgz", 39, "A", 3_600_000, dd_p39);
        assert!(rw_dd.contains("AND drive_id = $drive_id"));
    }
}
