use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, warn};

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
struct WsEnvelope {
    msg_type: String,
    value: Option<String>,
    error_type: Option<String>,
}

pub fn parse_stream_csv(csv: &str) -> Option<StreamFrame> {
    let mut parts = csv.split(',');
    let timestamp_ms = parts.next()?.trim().parse::<i64>().ok()?;
    let speed_mph = parse_opt_f64(parts.next());
    let odometer_mi = parse_opt_f64(parts.next());
    let soc = parse_opt_i16(parts.next());
    let elevation_m = parse_opt_f64(parts.next()).map(|v| v.round() as i16);
    let est_heading = parse_opt_i32(parts.next());
    let est_lat = parse_opt_f64(parts.next());
    let est_lng = parse_opt_f64(parts.next());
    let power_kw = parse_opt_f64(parts.next()).map(|v| v.round() as i16);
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

#[derive(Clone, Debug)]
pub enum StreamEvent {
    Frame(StreamFrame),
    Inactive,
    Error(String),
}

pub async fn run_stream_session(
    ws_url: &str,
    access_token: String,
    vehicle_tag: String,
    tx: mpsc::Sender<StreamEvent>,
) -> Result<()> {
    let (ws, _) = connect_async(ws_url)
        .await
        .map_err(|e| ApiError::Streaming(e.to_string()))?;

    let (mut write, mut read) = ws.split();
    let sub = serde_json::json!({
        "msg_type": "data:subscribe_oauth",
        "token": access_token,
        "value": STREAMING_FIELDS,
        "tag": vehicle_tag,
    });
    write
        .send(Message::Text(sub.to_string().into()))
        .await
        .map_err(|e| ApiError::Streaming(e.to_string()))?;

    while let Some(msg) = read.next().await {
        match msg {
            Ok(Message::Text(txt)) => {
                if let Ok(env) = serde_json::from_str::<WsEnvelope>(&txt) {
                    match env.msg_type.as_str() {
                        "data:update" => {
                            if let Some(val) = env.value.as_deref()
                                && let Some(frame) = parse_stream_csv(val)
                                && tx.send(StreamEvent::Frame(frame)).await.is_err()
                            {
                                break;
                            }
                        }
                        "data:error" => {
                            let err = env.error_type.unwrap_or_else(|| "unknown".to_owned());
                            debug!(error_type = %err, "tesla stream data:error");
                            if err == "vehicle_disconnected" || err == "vehicle_error" {
                                let _ = tx.send(StreamEvent::Inactive).await;
                                break;
                            }
                            let _ = tx.send(StreamEvent::Error(err)).await;
                        }
                        _ => {}
                    }
                }
            }
            Ok(Message::Close(_)) => {
                let _ = tx.send(StreamEvent::Inactive).await;
                break;
            }
            Err(e) => {
                warn!(error = %e, "tesla stream read error");
                let _ = tx.send(StreamEvent::Inactive).await;
                break;
            }
            _ => {}
        }
    }

    Ok(())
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
    }
}
