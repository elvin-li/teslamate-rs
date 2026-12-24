use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use chrono::{Duration, NaiveDateTime};
use serde::{Deserialize, Serialize};
use tm_core::{ChargeSnapshot, DriveSnapshot, VehicleDataSnapshot};

const KM_FACTOR: f64 = 0.62137119223733;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCsvFile {
    pub path: PathBuf,
    pub filename: String,
    pub year: i32,
    pub month: u32,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedImportRow {
    pub row_number: usize,
    pub reason: String,
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedRow {
    pub row_number: usize,
    pub timestamp_utc: NaiveDateTime,
    pub timestamp_ms: i64,
    pub state: Option<String>,
    pub vin: Option<String>,
    pub car_type: Option<String>,
    pub trim_badging: Option<String>,
    pub exterior_color: Option<String>,
    pub wheel_type: Option<String>,
    pub spoiler_type: Option<String>,
    pub snapshot: VehicleDataSnapshot,
}

/// Lists valid TeslaFi CSV files (`MMYYYY.csv`, `TeslaFiMMYYYY.csv`, `TeslaFiMYYYY.csv`)
/// sorted chronologically by `(year, month, path)`.
pub fn list_importable_csv_files(dir: &Path) -> Vec<ImportCsvFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(filename) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        if let Some((year, month)) = parse_import_filename(&filename) {
            files.push(ImportCsvFile {
                path,
                filename,
                year,
                month,
                size_bytes: meta.len(),
            });
        }
    }

    files.sort_by(|a, b| {
        a.year
            .cmp(&b.year)
            .then_with(|| a.month.cmp(&b.month))
            .then_with(|| a.path.cmp(&b.path))
    });
    files
}

fn parse_import_filename(name: &str) -> Option<(i32, u32)> {
    if !name.is_ascii() {
        return None;
    }
    let stem = name.strip_suffix(".csv")?;
    let (m_str, y_str) = if let Some(rest) = stem.strip_prefix("TeslaFi") {
        match rest.len() {
            6 => (&rest[..2], &rest[2..6]),
            5 => (&rest[..1], &rest[1..5]),
            _ => return None,
        }
    } else if stem.len() == 6 {
        (&stem[..2], &stem[2..6])
    } else {
        return None;
    };

    if !m_str.bytes().all(|b| b.is_ascii_digit()) || !y_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let month: u32 = m_str.parse().ok()?;
    let year: i32 = y_str.parse().ok()?;
    if (1..=12).contains(&month) && (1900..=2200).contains(&year) {
        Some((year, month))
    } else {
        None
    }
}

/// Constant-memory (`O(1)` RAM) streaming TeslaFi CSV parser that invokes callbacks per row,
/// preventing multi-hundred-MB heap spikes on multi-year CSV archives.
pub fn parse_teslafi_csv_streaming<R, FRow, FRej, E>(
    mut reader: R,
    tz_offset_secs: i32,
    mut on_row: FRow,
    mut on_reject: FRej,
) -> Result<(), E>
where
    R: BufRead,
    FRow: FnMut(ImportedRow) -> Result<(), E>,
    FRej: FnMut(RejectedImportRow) -> Result<(), E>,
    E: From<std::io::Error>,
{
    let Some(mut headers) = read_csv_record(&mut reader)? else {
        return Ok(());
    };
    if let Some(first) = headers.first_mut()
        && let Some(stripped) = first.strip_prefix('\u{feff}')
    {
        *first = stripped.to_owned();
    }
    if headers.len() == 1 {
        if !headers[0].trim().is_empty() {
            on_reject(RejectedImportRow {
                row_number: 1,
                reason: "unsupported_delimiter".to_owned(),
                fields: vec![],
            })?;
        }
        return Ok(());
    }

    let col_count = headers.len();
    let mut row_number = 1usize;

    while let Some(fields) = read_csv_record(&mut reader)? {
        row_number += 1;
        if fields.len() == 1 && fields[0].is_empty() {
            continue;
        }
        if fields.len() != col_count {
            on_reject(RejectedImportRow {
                row_number,
                reason: "column_count_mismatch".to_owned(),
                fields: vec!["columns".to_owned()],
            })?;
            continue;
        }

        match parse_row(row_number, &headers, &fields, tz_offset_secs) {
            Ok(row) => on_row(row)?,
            Err(rej) => on_reject(rej)?,
        }
    }

    Ok(())
}

/// Convenience reader collecting rows into `Vec`s (built atop `parse_teslafi_csv_streaming`).
pub fn parse_teslafi_csv_reader<R: BufRead>(
    reader: R,
    tz_offset_secs: i32,
) -> std::io::Result<(Vec<ImportedRow>, Vec<RejectedImportRow>)> {
    let mut rows = Vec::new();
    let mut rejected = Vec::new();
    parse_teslafi_csv_streaming::<_, _, _, std::io::Error>(
        reader,
        tz_offset_secs,
        |r| {
            rows.push(r);
            Ok(())
        },
        |rej| {
            rejected.push(rej);
            Ok(())
        },
    )?;
    Ok((rows, rejected))
}

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            break;
        }
        let nl_pos = avail.iter().position(|&b| b == b'\n');
        let take_len = nl_pos.map_or(avail.len(), |p| p + 1);
        if buf.len().saturating_add(take_len) > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "CSV record exceeds 1 MiB limit",
            ));
        }
        buf.extend_from_slice(&avail[..take_len]);
        reader.consume(take_len);
        if nl_pos.is_some() {
            break;
        }
    }
    if buf.is_empty() {
        return Ok(None);
    }
    String::from_utf8(buf).map(Some).map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid UTF-8 in CSV record: {e}"),
        )
    })
}

fn read_csv_record<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Vec<String>>> {
    const MAX_RECORD_BYTES: usize = 1024 * 1024;
    let mut record = String::new();
    let mut in_quotes = false;
    let mut field_start = true;
    loop {
        let remaining = MAX_RECORD_BYTES.saturating_sub(record.len());
        let Some(line) = read_bounded_line(reader, remaining.max(1))? else {
            if record.is_empty() {
                return Ok(None);
            }
            break;
        };
        if record.len().saturating_add(line.len()) > MAX_RECORD_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "CSV record exceeds 1 MiB limit",
            ));
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        if record.is_empty() && bytes.starts_with(b"\xEF\xBB\xBF") {
            i = 3;
        }
        while i < bytes.len() {
            let b = bytes[i];
            if in_quotes {
                if b == b'"' {
                    if bytes.get(i + 1) == Some(&b'"') {
                        i += 1;
                    } else {
                        in_quotes = false;
                    }
                }
            } else if field_start && b == b'"' {
                in_quotes = true;
                field_start = false;
            } else if b == b',' {
                field_start = true;
            } else if b != b'\r' && b != b'\n' {
                field_start = false;
            }
            i += 1;
        }
        record.push_str(&line);
        if !in_quotes {
            break;
        }
    }

    let stripped = record.strip_prefix('\u{feff}').unwrap_or(&record);
    let trimmed = stripped.trim_end_matches(['\r', '\n']);
    Ok(Some(split_csv_fields(trimmed)))
}

fn split_csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' && cur.is_empty() {
            in_quotes = true;
        } else if ch == ',' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

fn normalize_raw(val: &str) -> Option<&str> {
    let v = val.trim();
    if v.is_empty() || v == "None" || v == "none" {
        None
    } else {
        Some(v)
    }
}

fn parse_teslafi_datetime(raw: &str) -> Option<NaiveDateTime> {
    let s = raw.trim();
    const FORMATS: &[&str] = &[
        "%Y-%m-%d %H:%M:%S",
        "%m/%d/%Y %I:%M:%S %p",
        "%m/%d/%Y %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M",
    ];
    for fmt in FORMATS {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(dt);
        }
    }
    None
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim() {
        "TRUE" | "True" | "true" | "1" => Some(true),
        "FALSE" | "False" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_i16_rounded(raw: &str) -> Option<i16> {
    if let Ok(i) = raw.trim().parse::<i64>() {
        return i16::try_from(i).ok();
    }
    let f = raw.trim().parse::<f64>().ok()?;
    if !f.is_finite() {
        return None;
    }
    let r = f.round();
    if r >= i16::MIN as f64 && r <= i16::MAX as f64 {
        Some(r as i16)
    } else {
        None
    }
}

fn parse_i16_strict(raw: &str) -> Option<i16> {
    raw.trim().parse::<i16>().ok()
}

fn parse_i32_strict(raw: &str) -> Option<i32> {
    raw.trim().parse::<i32>().ok()
}

fn parse_f64_strict(raw: &str) -> Option<f64> {
    let f = raw.trim().parse::<f64>().ok()?;
    f.is_finite().then_some(f)
}

fn round_to(val: f64, decimals: u32) -> f64 {
    let factor = 10_f64.powi(decimals as i32);
    (val * factor).round() / factor
}

fn miles_to_km(miles: f64, decimals: u32) -> f64 {
    round_to(miles / KM_FACTOR, decimals)
}

fn mph_to_kmh(mph: f64) -> Option<i16> {
    let kmh = (mph / KM_FACTOR).round();
    if kmh >= i16::MIN as f64 && kmh <= i16::MAX as f64 {
        Some(kmh as i16)
    } else {
        None
    }
}

fn valid_text(s: &str, max_chars: Option<usize>) -> bool {
    if s.contains('\0') {
        return false;
    }
    if let Some(limit) = max_chars {
        s.trim_end_matches(' ').chars().count() <= limit
    } else {
        true
    }
}

fn within_numeric(val: f64, precision: u32, scale: u32) -> bool {
    let max_abs = 10_f64.powi((precision - scale) as i32);
    round_to(val.abs(), scale) < max_abs
}

fn parse_row(
    row_number: usize,
    headers: &[String],
    fields: &[String],
    tz_offset_secs: i32,
) -> Result<ImportedRow, RejectedImportRow> {
    let mut date_str: Option<&str> = None;
    for (h, val) in headers.iter().zip(fields.iter()) {
        if h == "Date" {
            date_str = normalize_raw(val);
            break;
        }
    }

    let Some(local_dt) = date_str.and_then(parse_teslafi_datetime) else {
        return Err(RejectedImportRow {
            row_number,
            reason: "invalid_date".to_owned(),
            fields: vec!["Date".to_owned()],
        });
    };

    let timestamp_utc = local_dt - Duration::seconds(tz_offset_secs as i64);
    let timestamp_ms = timestamp_utc.and_utc().timestamp_millis();

    let mut invalid_fields = Vec::new();
    let mut state: Option<String> = None;
    let mut vin: Option<String> = None;
    let mut car_type: Option<String> = None;
    let mut trim_badging: Option<String> = None;
    let mut exterior_color: Option<String> = None;
    let mut wheel_type: Option<String> = None;
    let mut spoiler_type: Option<String> = None;

    let mut snapshot = VehicleDataSnapshot {
        timestamp_ms: Some(timestamp_ms),
        drive: DriveSnapshot {
            timestamp_ms: Some(timestamp_ms),
            ..Default::default()
        },
        charge: ChargeSnapshot::default(),
        ..Default::default()
    };

    for (header, raw_val) in headers.iter().zip(fields.iter()) {
        let Some(val) = normalize_raw(raw_val) else {
            continue;
        };

        match header.as_str() {
            "Date" | "id" | "vehicle_id" | "scheduled_charging_start_time" => {}
            "state" => {
                if !valid_text(val, None) {
                    invalid_fields.push("state".to_owned());
                } else {
                    state = Some(match val {
                        "waking" | "shutdown" => "online".to_owned(),
                        other => other.to_owned(),
                    });
                }
            }
            "vin" => {
                if !valid_text(val, None) {
                    invalid_fields.push("vin".to_owned());
                } else {
                    vin = Some(val.to_owned());
                }
            }
            "display_name" => {
                if !valid_text(val, None) {
                    invalid_fields.push("display_name".to_owned());
                } else {
                    snapshot.display_name = Some(val.to_owned());
                }
            }
            "vehicle_name" => {
                if snapshot.display_name.is_none() && valid_text(val, None) {
                    snapshot.display_name = Some(val.to_owned());
                }
            }
            "car_type" => car_type = Some(val.to_owned()),
            "trim_badging" => {
                if !valid_text(val, None) {
                    invalid_fields.push("trim_badging".to_owned());
                } else {
                    trim_badging = Some(val.to_uppercase());
                }
            }
            "exterior_color" => {
                if !valid_text(val, None) {
                    invalid_fields.push("exterior_color".to_owned());
                } else {
                    exterior_color = Some(val.to_owned());
                }
            }
            "wheel_type" => {
                if !valid_text(val, None) {
                    invalid_fields.push("wheel_type".to_owned());
                } else {
                    wheel_type = Some(val.to_owned());
                }
            }
            "spoiler_type" => {
                if !valid_text(val, None) {
                    invalid_fields.push("spoiler_type".to_owned());
                } else {
                    spoiler_type = Some(val.to_owned());
                }
            }
            "latitude" => match parse_f64_strict(val) {
                Some(lat) if (-90.0..=90.0).contains(&lat) && within_numeric(lat, 8, 6) => {
                    snapshot.drive.latitude = Some(lat);
                }
                _ => invalid_fields.push("drive_state.latitude".to_owned()),
            },
            "longitude" => match parse_f64_strict(val) {
                Some(lon) if (-180.0..=180.0).contains(&lon) && within_numeric(lon, 9, 6) => {
                    snapshot.drive.longitude = Some(lon);
                }
                _ => invalid_fields.push("drive_state.longitude".to_owned()),
            },
            "speed" => match parse_f64_strict(val).and_then(mph_to_kmh) {
                Some(kmh) => snapshot.drive.speed_kmh = Some(kmh),
                None => invalid_fields.push("drive_state.speed".to_owned()),
            },
            "power" => match parse_i16_strict(val) {
                Some(p) => snapshot.drive.power_kw = Some(p),
                None => invalid_fields.push("drive_state.power".to_owned()),
            },
            "heading" => match parse_i32_strict(val) {
                Some(h) => snapshot.drive.heading = Some(h),
                None => invalid_fields.push("drive_state.heading".to_owned()),
            },
            "shift_state" => {
                if !valid_text(val, None) {
                    invalid_fields.push("drive_state.shift_state".to_owned());
                } else {
                    snapshot.drive.shift_state = Some(val.to_owned());
                }
            }
            "battery_level" => match parse_i16_rounded(val) {
                Some(v) => snapshot.charge.battery_level = Some(v),
                None => invalid_fields.push("charge_state.battery_level".to_owned()),
            },
            "usable_battery_level" => match parse_i16_rounded(val) {
                Some(v) => snapshot.charge.usable_battery_level = Some(v),
                None => invalid_fields.push("charge_state.usable_battery_level".to_owned()),
            },
            "ideal_battery_range" => match parse_f64_strict(val) {
                Some(mi) => {
                    let km = miles_to_km(mi, 2);
                    if within_numeric(km, 6, 2) {
                        snapshot.charge.ideal_battery_range_km = Some(km);
                    } else {
                        invalid_fields.push("charge_state.ideal_battery_range".to_owned());
                    }
                }
                None => invalid_fields.push("charge_state.ideal_battery_range".to_owned()),
            },
            "rated_battery_range" | "battery_range" => match parse_f64_strict(val) {
                Some(mi) => {
                    let km = miles_to_km(mi, 2);
                    if within_numeric(km, 6, 2) {
                        snapshot.charge.rated_battery_range_km = Some(km);
                    } else {
                        invalid_fields.push("charge_state.battery_range".to_owned());
                    }
                }
                None => invalid_fields.push("charge_state.battery_range".to_owned()),
            },
            "est_battery_range" => match parse_f64_strict(val) {
                Some(mi) => {
                    let km = miles_to_km(mi, 2);
                    if within_numeric(km, 6, 2) {
                        snapshot.charge.est_battery_range_km = Some(km);
                    } else {
                        invalid_fields.push("charge_state.est_battery_range".to_owned());
                    }
                }
                None => invalid_fields.push("charge_state.est_battery_range".to_owned()),
            },
            "odometer" => match parse_f64_strict(val) {
                Some(mi) => snapshot.odometer_km = Some(miles_to_km(mi, 6)),
                None => invalid_fields.push("vehicle_state.odometer".to_owned()),
            },
            "charge_energy_added" => match parse_f64_strict(val) {
                Some(kwh) if within_numeric(kwh, 8, 2) => {
                    snapshot.charge.charge_energy_added = Some(kwh);
                }
                _ => invalid_fields.push("charge_state.charge_energy_added".to_owned()),
            },
            "charger_actual_current" => match parse_i16_strict(val) {
                Some(v) => snapshot.charge.charger_actual_current = Some(v),
                None => invalid_fields.push("charge_state.charger_actual_current".to_owned()),
            },
            "charger_phases" => match parse_i16_strict(val) {
                Some(v) => snapshot.charge.charger_phases = Some(v),
                None => invalid_fields.push("charge_state.charger_phases".to_owned()),
            },
            "charger_pilot_current" => match parse_i16_strict(val) {
                Some(v) => snapshot.charge.charger_pilot_current = Some(v),
                None => invalid_fields.push("charge_state.charger_pilot_current".to_owned()),
            },
            "charger_power" => match parse_i16_strict(val) {
                Some(v) => snapshot.charge.charger_power = Some(v),
                None => invalid_fields.push("charge_state.charger_power".to_owned()),
            },
            "charger_voltage" => match parse_i16_strict(val) {
                Some(v) => snapshot.charge.charger_voltage = Some(v),
                None => invalid_fields.push("charge_state.charger_voltage".to_owned()),
            },
            "conn_charge_cable" => {
                if valid_text(val, Some(255)) {
                    snapshot.charge.conn_charge_cable = Some(val.to_owned());
                } else {
                    invalid_fields.push("charge_state.conn_charge_cable".to_owned());
                }
            }
            "fast_charger_brand" => {
                if valid_text(val, Some(255)) {
                    snapshot.charge.fast_charger_brand = Some(val.to_owned());
                } else {
                    invalid_fields.push("charge_state.fast_charger_brand".to_owned());
                }
            }
            "fast_charger_type" => {
                if valid_text(val, Some(255)) {
                    snapshot.charge.fast_charger_type = Some(val.to_owned());
                } else {
                    invalid_fields.push("charge_state.fast_charger_type".to_owned());
                }
            }
            "charging_state" => {
                if valid_text(val, None) {
                    snapshot.charge.charging_state = Some(val.to_owned());
                } else {
                    invalid_fields.push("charge_state.charging_state".to_owned());
                }
            }
            "battery_heater_on" => match parse_bool(val) {
                Some(b) => snapshot.charge.battery_heater_on = Some(b),
                None => invalid_fields.push("charge_state.battery_heater_on".to_owned()),
            },
            "fast_charger_present" => match parse_bool(val) {
                Some(b) => snapshot.charge.fast_charger_present = Some(b),
                None => invalid_fields.push("charge_state.fast_charger_present".to_owned()),
            },
            "not_enough_power_to_heat" => match parse_bool(val) {
                Some(b) => snapshot.charge.not_enough_power_to_heat = Some(b),
                None => invalid_fields.push("charge_state.not_enough_power_to_heat".to_owned()),
            },
            "outside_temp" => match parse_f64_strict(val) {
                Some(t) if within_numeric(t, 4, 1) => snapshot.outside_temp = Some(t),
                _ => invalid_fields.push("climate_state.outside_temp".to_owned()),
            },
            "inside_temp" => match parse_f64_strict(val) {
                Some(t) if within_numeric(t, 4, 1) => snapshot.inside_temp = Some(t),
                _ => invalid_fields.push("climate_state.inside_temp".to_owned()),
            },
            "fan_status" => match parse_i32_strict(val) {
                Some(v) => snapshot.fan_status = Some(v),
                None => invalid_fields.push("climate_state.fan_status".to_owned()),
            },
            "driver_temp_setting" => match parse_f64_strict(val) {
                Some(t) if within_numeric(t, 4, 1) => snapshot.driver_temp_setting = Some(t),
                _ => invalid_fields.push("climate_state.driver_temp_setting".to_owned()),
            },
            "passenger_temp_setting" => match parse_f64_strict(val) {
                Some(t) if within_numeric(t, 4, 1) => snapshot.passenger_temp_setting = Some(t),
                _ => invalid_fields.push("climate_state.passenger_temp_setting".to_owned()),
            },
            "battery_heater" => match parse_bool(val) {
                Some(b) => snapshot.battery_heater = Some(b),
                None => invalid_fields.push("climate_state.battery_heater".to_owned()),
            },
            "battery_heater_no_power" => match parse_bool(val) {
                Some(b) => snapshot.battery_heater_no_power = Some(b),
                None => invalid_fields.push("climate_state.battery_heater_no_power".to_owned()),
            },
            "is_climate_on" => match parse_bool(val) {
                Some(b) => snapshot.is_climate_on = Some(b),
                None => invalid_fields.push("climate_state.is_climate_on".to_owned()),
            },
            "is_rear_defroster_on" => match parse_bool(val) {
                Some(b) => snapshot.is_rear_defroster_on = Some(b),
                None => invalid_fields.push("climate_state.is_rear_defroster_on".to_owned()),
            },
            "is_front_defroster_on" => match parse_bool(val) {
                Some(b) => snapshot.is_front_defroster_on = Some(b),
                None => invalid_fields.push("climate_state.is_front_defroster_on".to_owned()),
            },
            "car_version" => {
                if valid_text(val, Some(255)) {
                    snapshot.car_version = Some(val.to_owned());
                } else {
                    invalid_fields.push("vehicle_state.car_version".to_owned());
                }
            }
            "tpms_pressure_fl" => match parse_f64_strict(val) {
                Some(p) if within_numeric(p, 4, 1) => snapshot.tpms_pressure_fl = Some(p),
                _ => invalid_fields.push("vehicle_state.tpms_pressure_fl".to_owned()),
            },
            "tpms_pressure_fr" => match parse_f64_strict(val) {
                Some(p) if within_numeric(p, 4, 1) => snapshot.tpms_pressure_fr = Some(p),
                _ => invalid_fields.push("vehicle_state.tpms_pressure_fr".to_owned()),
            },
            "tpms_pressure_rl" => match parse_f64_strict(val) {
                Some(p) if within_numeric(p, 4, 1) => snapshot.tpms_pressure_rl = Some(p),
                _ => invalid_fields.push("vehicle_state.tpms_pressure_rl".to_owned()),
            },
            "tpms_pressure_rr" => match parse_f64_strict(val) {
                Some(p) if within_numeric(p, 4, 1) => snapshot.tpms_pressure_rr = Some(p),
                _ => invalid_fields.push("vehicle_state.tpms_pressure_rr".to_owned()),
            },
            _ => {}
        }
    }

    if !invalid_fields.is_empty() {
        return Err(RejectedImportRow {
            row_number,
            reason: "invalid_fields".to_owned(),
            fields: invalid_fields,
        });
    }

    Ok(ImportedRow {
        row_number,
        timestamp_utc,
        timestamp_ms,
        state,
        vin,
        car_type,
        trim_badging,
        exterior_color,
        wheel_type,
        spoiler_type,
        snapshot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn lists_and_sorts_valid_teslafi_csv_files() {
        let tmp = std::env::temp_dir().join(format!("tm_importer_ls_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        for name in [
            "TeslaFi122023.csv",
            "TeslaFi22023.csv",
            "012023.csv",
            "TeslaFi102022.csv",
            "not_a_csv.txt",
            "random.csv",
            "132023.csv",
        ] {
            fs::write(tmp.join(name), "Date,battery_level\n").unwrap();
        }
        fs::create_dir_all(tmp.join("032023.csv")).unwrap();

        let files = list_importable_csv_files(&tmp);
        let names: Vec<&str> = files.iter().map(|f| f.filename.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "TeslaFi102022.csv",
                "012023.csv",
                "TeslaFi22023.csv",
                "TeslaFi122023.csv"
            ]
        );
        assert_eq!(files[0].year, 2022);
        assert_eq!(files[0].month, 10);
        assert_eq!(files[2].year, 2023);
        assert_eq!(files[2].month, 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_teslafi_csv_with_unit_conversions_timezones_and_rejections() {
        let csv = concat!(
            "\u{feff}Date,state,shift_state,speed,power,odometer,battery_level,usable_battery_level,",
            "ideal_battery_range,rated_battery_range,latitude,longitude,outside_temp,inside_temp,",
            "charging_state,charger_power,charge_energy_added,display_name,is_climate_on\n",
            "2023-05-01 10:00:00,online,D,62,15,1000.0,80.4,79,200.0,210.0,37.774900,-122.419400,18.5,21.0,Disconnected,0,0.0,\"My \"\"Tesla\"\"\",TRUE\n",
            "5/1/2023 1:15:30 PM,waking,,0,0,1000.0,80,79,200.0,210.0,37.774900,-122.419400,19.0,21.5,Charging,11,3.25,My Tesla,FALSE\n",
            "bad-date,online,P,0,0,1000.0,80,79,200.0,210.0,37.77,-122.41,19.0,21.5,Complete,0,0.0,My Tesla,false\n",
            "2023-05-01 10:05:00,online,P,0,0,1000.0\n",
            "2023-05-01 10:10:00,online,P,not_a_number,0,1000.0,80,79,200.0,210.0,37.77,-122.41,19.0,21.5,Complete,0,0.0,My Tesla,false\n"
        );

        // tz_offset_secs = -18000 (UTC-5): 10:00 local -> 15:00 UTC
        let (rows, rejected) = parse_teslafi_csv_reader(Cursor::new(csv.as_bytes()), -18_000).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rejected.len(), 3);

        let r0 = &rows[0];
        assert_eq!(r0.row_number, 2);
        assert_eq!(
            r0.timestamp_utc,
            NaiveDateTime::parse_from_str("2023-05-01 15:00:00", "%Y-%m-%d %H:%M:%S").unwrap()
        );
        assert_eq!(r0.state.as_deref(), Some("online"));
        assert_eq!(r0.snapshot.drive.shift_state.as_deref(), Some("D"));
        assert_eq!(r0.snapshot.drive.speed_kmh, Some(100)); // 62 mph -> ~100 km/h
        assert_eq!(r0.snapshot.drive.power_kw, Some(15));
        assert_eq!(r0.snapshot.charge.battery_level, Some(80));
        assert_eq!(r0.snapshot.charge.usable_battery_level, Some(79));
        assert!((r0.snapshot.charge.ideal_battery_range_km.unwrap() - 321.87).abs() < 0.05);
        assert!((r0.snapshot.charge.rated_battery_range_km.unwrap() - 337.96).abs() < 0.05);
        assert!((r0.snapshot.odometer_km.unwrap() - 1609.344).abs() < 0.01);
        assert_eq!(r0.snapshot.outside_temp, Some(18.5));
        assert_eq!(r0.snapshot.inside_temp, Some(21.0));
        assert_eq!(r0.snapshot.display_name.as_deref(), Some("My \"Tesla\""));
        assert_eq!(r0.snapshot.is_climate_on, Some(true));

        let r1 = &rows[1];
        assert_eq!(r1.row_number, 3);
        assert_eq!(r1.state.as_deref(), Some("online")); // "waking" -> "online"
        assert_eq!(
            r1.timestamp_utc,
            NaiveDateTime::parse_from_str("2023-05-01 18:15:30", "%Y-%m-%d %H:%M:%S").unwrap()
        );
        assert_eq!(r1.snapshot.charge.charging_state.as_deref(), Some("Charging"));
        assert_eq!(r1.snapshot.charge.charger_power, Some(11));
        assert_eq!(r1.snapshot.charge.charge_energy_added, Some(3.25));
        assert_eq!(r1.snapshot.is_climate_on, Some(false));

        assert_eq!(rejected[0].row_number, 4);
        assert_eq!(rejected[0].reason, "invalid_date");
        assert_eq!(rejected[1].row_number, 5);
        assert_eq!(rejected[1].reason, "column_count_mismatch");
        assert_eq!(rejected[2].row_number, 6);
        assert_eq!(rejected[2].reason, "invalid_fields");
        assert_eq!(rejected[2].fields, vec!["drive_state.speed"]);
    }

    #[test]
    fn handles_bom_before_quoted_header_and_rejects_oversized_line() {
        let csv = "\u{feff}\"Date\",\"Latitude\",\"Longitude\"\n2023-05-01 10:00:00,31.23,121.47\n";
        let (rows, rejected) = parse_teslafi_csv_reader(Cursor::new(csv.as_bytes()), 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rejected.is_empty());

        let mut giant = String::from("Date,Latitude,Longitude\n");
        giant.extend(std::iter::repeat_n('x', 1024 * 1024 + 32));
        let err = parse_teslafi_csv_reader(Cursor::new(giant.as_bytes()), 0).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
