use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, info, warn};

use crate::error::{ApiError, Result};

const STREAMING_FIELDS: &str =
    "speed,odometer,soc,elevation,est_heading,est_lat,est_lng,power,shift_state,range,est_range,heading";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamFrame {
    pub timestamp_ms: i64,
    pub speed_mph: Option<f64>,
    pub odometer_mi: Option<f64>,
    pub soc: Option<i16>,
    pub elevation_m: Option<i16>,
    pub est_heading: Option<i32>,
    pub est_lat: Option<f64>,
    pub est_lng: Option<f64>,
    pub power_kw: Option<i16>,
    pub shift_state: Option<String>,
    pub range_mi: Option<f64>,
    pub est_range_mi: Option<f64>,
    pub heading: Option<i32>,
}

#[derive(Deserialize)]
struct WsEnvelope<'a> {
    #[serde(borrow)]
    msg_type: std::borrow::Cow<'a, str>,
    #[serde(borrow, default)]
    tag: Option<std::borrow::Cow<'a, str>>,
    connection_timeout: Option<u64>,
    #[serde(borrow, default)]
    value: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default)]
    error_type: Option<std::borrow::Cow<'a, str>>,
}

impl<'a> WsEnvelope<'a> {
    fn value_str(&self) -> Option<std::borrow::Cow<'a, str>> {
        let raw = self.value?.get();
        if !raw.starts_with('"') {
            return None;
        }
        serde_json::from_str::<std::borrow::Cow<'a, str>>(raw).ok()
    }
}

/// Validates streaming frame fields against Tesla's expected layout (upstream `valid?/1`),
/// dropping garbled frames where values land in the wrong CSV columns.
fn decode_ws_envelope(msg: &Message) -> Option<WsEnvelope<'_>> {
    match msg {
        Message::Text(txt) => serde_json::from_str::<WsEnvelope<'_>>(txt).ok(),
        Message::Binary(bin) => serde_json::from_slice::<WsEnvelope<'_>>(bin).ok(),
        _ => None,
    }
}

pub fn is_valid_frame(frame: &StreamFrame) -> bool {
    let valid_shift = frame
        .shift_state
        .as_deref()
        .is_none_or(|s| matches!(s, "P" | "D" | "N" | "R"));
    let valid_lat = frame
        .est_lat
        .is_none_or(|lat| lat.is_finite() && lat.abs() <= 90.0);
    let valid_lng = frame
        .est_lng
        .is_none_or(|lng| lng.is_finite() && lng.abs() <= 180.0);
    let valid_soc = frame.soc.is_none_or(|s| (0..=100).contains(&s));
    let valid_speed = frame
        .speed_mph
        .is_none_or(|s| s.is_finite() && (-5.0..=300.0).contains(&s));
    valid_shift && valid_lat && valid_lng && valid_soc && valid_speed
}

fn round_checked_i16(v: f64, min: f64, max: f64) -> Option<i16> {
    if v.is_finite() && (min..=max).contains(&v) {
        Some(v.round() as i16)
    } else {
        None
    }
}

pub fn parse_stream_csv(csv: &str) -> Option<StreamFrame> {
    let mut parts = csv.split(',');
    let timestamp_ms = parts.next()?.trim().parse::<i64>().ok()?;
    let speed_mph = parse_opt_f64(parts.next());
    let odometer_mi = parse_opt_f64(parts.next());
    let soc = parse_opt_i16(parts.next());
    let raw_elev = parts.next().map(str::trim).unwrap_or("");
    let elevation_m = if raw_elev.is_empty() {
        None
    } else {
        Some(round_checked_i16(raw_elev.parse::<f64>().ok()?, -1_000.0, 12_000.0)?)
    };
    let est_heading = parse_opt_i32(parts.next());
    let est_lat = parse_opt_f64(parts.next());
    let est_lng = parse_opt_f64(parts.next());
    let raw_power = parts.next().map(str::trim).unwrap_or("");
    let power_kw = if raw_power.is_empty() {
        None
    } else {
        Some(round_checked_i16(raw_power.parse::<f64>().ok()?, -2_000.0, 2_000.0)?)
    };
    let shift_state = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let range_mi = parse_opt_f64(parts.next());
    let est_range_mi = parse_opt_f64(parts.next());
    let heading = parse_opt_i32(parts.next());

    Some(StreamFrame {
        timestamp_ms,
        speed_mph,
        odometer_mi,
        soc,
        elevation_m,
        est_heading,
        est_lat,
        est_lng,
        power_kw,
        shift_state,
        range_mi,
        est_range_mi,
        heading,
    })
}

fn parse_opt_f64(s: Option<&str>) -> Option<f64> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn parse_opt_i16(s: Option<&str>) -> Option<i16> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse::<i16>().ok())
}

fn parse_opt_i32(s: Option<&str>) -> Option<i32> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse::<i32>().ok())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamBlindKind {
    Connection,
    Garbled,
    TooManyDisconnects,
    TokensExpired,
}

#[derive(Clone, Debug)]
pub enum StreamEvent {
    Connected,
    Blind(StreamBlindKind),
    Frame(StreamFrame),
    VehicleOffline,
    Inactive,
    Stopped,
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamSessionEnd {
    Timeout { had_data: bool, active_motion: bool },
    TooManyDisconnects,
    TokenExpired,
    Reconnect { reason: String, had_data: bool },
    Closed,
}

pub async fn run_stream_session(
    ws_url: &str,
    access_token: String,
    vehicle_tag: String,
    tx: mpsc::Sender<StreamEvent>,
    mut stop_rx: tokio::sync::watch::Receiver<bool>,
    initial_timeout_secs: u64,
) -> Result<StreamSessionEnd> {
    if *stop_rx.borrow() {
        return Ok(StreamSessionEnd::Closed);
    }
    let ws = tokio::select! {
        res = tokio::time::timeout(Duration::from_secs(15), connect_async(ws_url)) => {
            let (ws, _) = res
                .map_err(|_| ApiError::Streaming("websocket connect timeout".to_owned()))?
                .map_err(|e| ApiError::Streaming(e.to_string()))?;
            ws
        }
        res = stop_rx.changed() => {
            if res.is_err() || *stop_rx.borrow() {
                return Ok(StreamSessionEnd::Closed);
            }
            return Ok(StreamSessionEnd::Closed);
        }
    };

    let (mut write, mut read) = ws.split();
    let sub = serde_json::json!({
        "msg_type": "data:subscribe_oauth",
        "token": access_token,
        "value": STREAMING_FIELDS,
        "tag": vehicle_tag,
    });
    let sub_text = sub.to_string();
    tokio::time::timeout(
        Duration::from_secs(10),
        write.send(Message::Text(sub_text.clone().into())),
    )
    .await
    .map_err(|_| ApiError::Streaming("initial subscribe send timed out".to_owned()))?
    .map_err(|e| ApiError::Streaming(e.to_string()))?;

    let mut had_data = false;
    let mut sent_connected = false;
    let mut disconnects: u32 = 0;
    let mut garbled: u32 = 0;
    let mut last_shift: Option<String> = None;
    let mut last_active_motion = false;
    let mut ping_interval = tokio::time::interval(Duration::from_secs(25));
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ping_interval.tick().await;
    let init_dur = Duration::from_secs(initial_timeout_secs.max(5));
    let deadline = tokio::time::sleep_until(tokio::time::Instant::now() + init_dur);
    tokio::pin!(deadline);

    let end = loop {
        if *stop_rx.borrow() {
            break StreamSessionEnd::Closed;
        }
        let recv_timeout = Duration::from_secs(if had_data { 30 } else { initial_timeout_secs.max(5) });
        let next_msg = tokio::select! {
            res = stop_rx.changed() => {
                if res.is_err() || *stop_rx.borrow() {
                    break StreamSessionEnd::Closed;
                }
                continue;
            }
            _ = ping_interval.tick() => {
                if !matches!(
                    tokio::time::timeout(
                        Duration::from_secs(10),
                        write.send(Message::Ping(Vec::new().into())),
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    break StreamSessionEnd::Reconnect {
                        reason: "ping failed".to_owned(),
                        had_data,
                    };
                }
                continue;
            }
            _ = &mut deadline => {
                break StreamSessionEnd::Timeout {
                    had_data,
                    active_motion: last_active_motion,
                };
            }
            item = read.next() => {
                // Do NOT reset `deadline` on Ping/Pong keepalives so a hung telemetry feed still times out
                item
            }
        };

        let Some(msg) = next_msg else {
            break StreamSessionEnd::Reconnect {
                reason: "stream ended".to_owned(),
                had_data,
            };
        };

        match msg {
            Ok(Message::Ping(payload)) => {
                let _ = tokio::time::timeout(
                    Duration::from_secs(10),
                    write.send(Message::Pong(payload)),
                )
                .await;
            }
            Ok(ref msg @ (Message::Text(_) | Message::Binary(_))) => {
                let Some(env) = decode_ws_envelope(msg) else {
                    continue;
                };
                match env.msg_type.as_ref() {
                    "control:hello" => {
                        deadline.as_mut().reset(tokio::time::Instant::now() + recv_timeout);
                        debug!(
                            connection_timeout = ?env.connection_timeout,
                            "tesla stream control:hello"
                        );
                        if !sent_connected {
                            sent_connected = true;
                            if tx.send(StreamEvent::Connected).await.is_err() {
                                break StreamSessionEnd::Closed;
                            }
                        }
                    }
                    "data:update" => {
                        if env.tag.as_deref().is_some_and(|t| t != vehicle_tag) {
                            continue;
                        }
                        let val_cow = env.value_str();
                        let valid_frame = val_cow
                            .as_deref()
                            .and_then(parse_stream_csv)
                            .filter(is_valid_frame);
                        let Some(frame) = valid_frame else {
                            garbled += 1;
                            debug!(value = ?env.value, garbled, "ignored unparseable or garbled tesla stream frame");
                            if garbled >= 5 {
                                let _ = tx.send(StreamEvent::Blind(StreamBlindKind::Garbled)).await;
                                break StreamSessionEnd::Reconnect {
                                    reason: "garbled frames".to_owned(),
                                    had_data,
                                };
                            }
                            continue;
                        };
                        if !sent_connected {
                            sent_connected = true;
                            if tx.send(StreamEvent::Connected).await.is_err() {
                                break StreamSessionEnd::Closed;
                            }
                        }
                        if !had_data {
                            info!(tag = %vehicle_tag, "tesla stream receiving telemetry");
                        }
                        had_data = true;
                        deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(30));
                        disconnects = 0;
                        garbled = 0;
                        last_active_motion = matches!(frame.shift_state.as_deref(), Some("D" | "R" | "N"))
                            || frame.speed_mph.is_some_and(|s| s > 0.5);
                        last_shift = frame.shift_state.clone();
                        if tx.send(StreamEvent::Frame(frame)).await.is_err() {
                            break StreamSessionEnd::Closed;
                        }
                    }
                    "data:error" => {
                        if env.tag.as_deref().is_some_and(|t| t != vehicle_tag) {
                            continue;
                        }
                        let val_cow = env.value_str();
                        let err_type = env.error_type.as_deref().unwrap_or("unknown");
                        let val_str = val_cow.as_deref().unwrap_or_default();
                        match err_type {
                            "vehicle_disconnected" => {
                                disconnects += 1;
                                if disconnects >= 10 {
                                    warn!("too many vehicle_disconnected events from streaming API");
                                    break StreamSessionEnd::TooManyDisconnects;
                                }
                                let secs = if matches!(
                                    last_shift.as_deref(),
                                    Some("P" | "D" | "N" | "R")
                                ) {
                                    (1.3_f64.powi(disconnects as i32)).clamp(1.0, 8.0)
                                } else {
                                    (2.0_f64.powi(disconnects as i32)).clamp(15.0, 30.0)
                                };
                                debug!(disconnects, backoff_sec = secs, "tesla stream vehicle_disconnected, resubscribing");
                                let backoff_deadline = tokio::time::Instant::now() + Duration::from_secs_f64(secs);
                                let mut backoff_end = None;
                                loop {
                                    tokio::select! {
                                        res = stop_rx.changed() => {
                                            if res.is_err() || *stop_rx.borrow() {
                                                backoff_end = Some(StreamSessionEnd::Closed);
                                                break;
                                            }
                                        }
                                        _ = tokio::time::sleep_until(backoff_deadline) => break,
                                        item = read.next() => {
                                            match item {
                                                Some(Ok(Message::Ping(payload))) => {
                                                    let _ = tokio::time::timeout(
                                                        Duration::from_secs(10),
                                                        write.send(Message::Pong(payload)),
                                                    )
                                                    .await;
                                                }
                                                Some(Ok(Message::Close(_))) | None => {
                                                    backoff_end = Some(StreamSessionEnd::Reconnect {
                                                        reason: "closed during backoff".to_owned(),
                                                        had_data,
                                                    });
                                                    break;
                                                }
                                                Some(Err(e)) => {
                                                    backoff_end = Some(StreamSessionEnd::Reconnect {
                                                        reason: e.to_string(),
                                                        had_data,
                                                    });
                                                    break;
                                                }
                                                Some(Ok(_)) => {}
                                            }
                                        }
                                    }
                                }
                                if let Some(early) = backoff_end {
                                    break early;
                                }
                                if !matches!(
                                    tokio::time::timeout(
                                        Duration::from_secs(10),
                                        write.send(Message::Text(sub_text.clone().into())),
                                    )
                                    .await,
                                    Ok(Ok(()))
                                ) {
                                    break StreamSessionEnd::Reconnect {
                                        reason: "resubscribe send failed".to_owned(),
                                        had_data,
                                    };
                                }
                                deadline.as_mut().reset(tokio::time::Instant::now() + recv_timeout);
                            }
                            "vehicle_error" => {
                                if val_str.contains("Vehicle is offline") {
                                    info!("tesla streaming API: vehicle offline");
                                    if tx.send(StreamEvent::VehicleOffline).await.is_err() {
                                        break StreamSessionEnd::Closed;
                                    }
                                } else {
                                    warn!(error = val_str, "tesla stream vehicle_error");
                                }
                            }
                            "client_error" => {
                                if val_str.contains("Can't validate token") {
                                    warn!("tesla streaming API: token expired");
                                    break StreamSessionEnd::TokenExpired;
                                }
                                warn!(error = val_str, "tesla stream client_error");
                                break StreamSessionEnd::Reconnect {
                                    reason: val_str.to_owned(),
                                    had_data,
                                };
                            }
                            _ => {
                                warn!(error_type = %err_type, error = val_str, "tesla stream data:error");
                                let _ = tx.send(StreamEvent::Error(err_type.to_owned())).await;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Message::Close(_)) => {
                break StreamSessionEnd::Reconnect {
                    reason: "closed by peer".to_owned(),
                    had_data,
                };
            }
            Err(e) => {
                warn!(error = %e, "tesla stream read error");
                break StreamSessionEnd::Reconnect {
                    reason: e.to_string(),
                    had_data,
                };
            }
            _ => {}
        }
    };

    match &end {
        StreamSessionEnd::Closed => {}
        StreamSessionEnd::TooManyDisconnects => {
            let _ = tx
                .send(StreamEvent::Blind(StreamBlindKind::TooManyDisconnects))
                .await;
        }
        StreamSessionEnd::TokenExpired => {
            let _ = tx
                .send(StreamEvent::Blind(StreamBlindKind::TokensExpired))
                .await;
        }
        StreamSessionEnd::Reconnect { reason, .. } if reason == "garbled frames" => {}
        StreamSessionEnd::Timeout {
            active_motion: false,
            ..
        } if sent_connected => {
            // Parked/idle cars simply send no `data:update` frames after `control:hello`;
            // do NOT emit `StreamBlind(Connection)` or we trigger vampire-drain polling.
        }
        StreamSessionEnd::Timeout { .. } | StreamSessionEnd::Reconnect { .. } => {
            let _ = tx
                .send(StreamEvent::Blind(StreamBlindKind::Connection))
                .await;
        }
    }

    if matches!(end, StreamSessionEnd::Closed) {
        let unsub = serde_json::json!({
            "msg_type": "data:unsubscribe",
            "tag": vehicle_tag,
        })
        .to_string();
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            let _ = write.send(Message::Text(unsub.into())).await;
            let _ = write.send(Message::Close(None)).await;
        })
        .await;
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tesla_streaming_csv_with_empty_fields() {
        let csv = "1700000000123,65.5,12345.67,78,142,180,31.2304,121.4737,24,D,245.1,238.4,181";
        let f = parse_stream_csv(csv).unwrap();
        assert_eq!(f.timestamp_ms, 1_700_000_000_123);
        assert_eq!(f.speed_mph, Some(65.5));
        assert_eq!(f.soc, Some(78));
        assert_eq!(f.elevation_m, Some(142));
        assert_eq!(f.power_kw, Some(24));
        assert_eq!(f.shift_state.as_deref(), Some("D"));

        // Subsystem fake-online probe frame: power is empty -> None
        let fake_csv = "1700000005000,,12345.67,78,,180,31.2304,121.4737,,,,,";
        let f2 = parse_stream_csv(fake_csv).unwrap();
        assert_eq!(f2.power_kw, None);
        assert_eq!(f2.speed_mph, None);
        assert!(is_valid_frame(&f));
        assert!(is_valid_frame(&f2));
    }

    #[test]
    fn rejects_garbled_shift_state_or_out_of_range_coords() {
        let mut bad_shift = parse_stream_csv("1700000000123,10,,50,,,31.2,121.4,5,X,,,").unwrap();
        assert!(!is_valid_frame(&bad_shift));

        bad_shift.shift_state = Some("D".to_owned());
        bad_shift.est_lat = Some(95.0);
        assert!(!is_valid_frame(&bad_shift));

        bad_shift.est_lat = Some(31.2);
        bad_shift.est_lng = Some(181.0);
        assert!(!is_valid_frame(&bad_shift));
    }

    #[test]
    fn decode_ws_envelope_accepts_text_and_binary_frames() {
        let raw = r#"{"msg_type":"data:update","tag":"2000","value":"1700000000123,10"}"#;
        let text_msg = Message::Text(raw.into());
        let text_env = decode_ws_envelope(&text_msg).unwrap();
        assert_eq!(text_env.msg_type, "data:update");
        assert_eq!(text_env.tag.as_deref(), Some("2000"));

        let bin_msg = Message::Binary(raw.as_bytes().to_vec().into());
        let bin_env = decode_ws_envelope(&bin_msg).unwrap();
        assert_eq!(bin_env.msg_type, "data:update");
        assert_eq!(bin_env.value_str().as_deref(), Some("1700000000123,10"));

        // Non-string `value` payloads in control frames must not reject the envelope
        let non_str_msg = Message::Text(r#"{"msg_type":"control:hello","connection_timeout":30000,"value":123}"#.into());
        let ctrl_env = decode_ws_envelope(&non_str_msg).unwrap();
        assert_eq!(ctrl_env.msg_type, "control:hello");
        assert_eq!(ctrl_env.value_str(), None);

        assert!(decode_ws_envelope(&Message::Ping(Vec::new().into())).is_none());
        assert!(decode_ws_envelope(&Message::Binary(b"not json".to_vec().into())).is_none());
    }
}
