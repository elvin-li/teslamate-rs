use serde::Deserialize;
use tm_core::{
    CarSettings, ChargeSnapshot, DriveSnapshot, Effect, InputEvent, StreamSnapshot,
    VehicleDataSnapshot, VehiclePhase, VehicleState, transition,
};

#[derive(Deserialize)]
struct Suite {
    scenarios: Vec<Scenario>,
}

#[derive(Deserialize)]
struct Scenario {
    name: String,
    initial_state: String,
    settings: SettingsSpec,
    events: Vec<EventSpec>,
}

#[derive(Deserialize)]
struct SettingsSpec {
    suspend_min: i32,
    suspend_after_idle_min: i32,
    req_not_unlocked: bool,
    use_streaming_api: bool,
}

#[derive(Deserialize)]
struct EventSpec {
    kind: String,
    #[serde(default)]
    advance_sec: u64,
    state: Option<String>,
    shift_state: Option<String>,
    charging_state: Option<String>,
    speed: Option<i16>,
    power: Option<i16>,
    odometer: Option<f64>,
    charger_power: Option<i16>,
    battery_level: Option<i16>,
    locked: Option<bool>,
    sentry_mode: Option<bool>,
    is_preconditioning: Option<bool>,
    is_user_present: Option<bool>,
    climate_keeper_mode: Option<String>,
    doors_open: Option<bool>,
    trunk_open: Option<bool>,
    software_update_status: Option<String>,
    download_perc: Option<i16>,
    expect_state: Option<String>,
    expect_effects: Option<Vec<String>>,
    expect_no_effect: Option<String>,
}

fn parse_phase(s: &str) -> VehiclePhase {
    match s {
        "Start" => VehiclePhase::Start,
        "Online" => VehiclePhase::Online,
        "Driving" => VehiclePhase::Driving,
        "Charging" => VehiclePhase::Charging,
        "Updating" => VehiclePhase::Updating,
        "Suspended" => VehiclePhase::Suspended,
        "Asleep" => VehiclePhase::Asleep,
        "Offline" => VehiclePhase::Offline,
        other => panic!("unknown phase {other}"),
    }
}

fn effect_name(e: &Effect) -> &'static str {
    match e {
        Effect::PollVehicleSummary => "PollVehicleSummary",
        Effect::FetchVehicleData => "FetchVehicleData",
        Effect::ScheduleFetch { .. } => "ScheduleFetch",
        Effect::ConnectStream => "ConnectStream",
        Effect::DisconnectStream => "DisconnectStream",
        Effect::RecordDbState { .. } => "RecordDbState",
        Effect::StartDrive { .. } => "StartDrive",
        Effect::RecordPosition { .. } => "RecordPosition",
        Effect::CloseDrive { .. } => "CloseDrive",
        Effect::RecordOfflineCharge { .. } => "RecordOfflineCharge",
        Effect::StartCharging { .. } => "StartCharging",
        Effect::RecordCharge { .. } => "RecordCharge",
        Effect::CompleteCharging { .. } => "CompleteCharging",
        Effect::StartUpdate { .. } => "StartUpdate",
        Effect::FinishUpdate { .. } => "FinishUpdate",
        Effect::CancelUpdate { .. } => "CancelUpdate",
        Effect::FlushPositions => "FlushPositions",
        Effect::BroadcastSummary => "BroadcastSummary",
    }
}

#[test]
fn replays_vehicle_characterization_suite() {
    let raw = include_str!("../../../tests/fixtures/vehicle_characterization.json");
    let suite: Suite = serde_json::from_str(raw).unwrap();
    assert!(!suite.scenarios.is_empty());

    for sc in suite.scenarios {
        let mut now_ms = 1_000_000u64;
        let mut state = VehicleState::new(now_ms);
        state.phase = parse_phase(&sc.initial_state);
        if state.phase == VehiclePhase::Driving {
            state.active_drive_id = Some(1);
        } else if state.phase == VehiclePhase::Charging {
            state.active_charging_id = Some(1);
        }

        let settings = CarSettings {
            suspend_min: sc.settings.suspend_min,
            suspend_after_idle_min: sc.settings.suspend_after_idle_min,
            req_not_unlocked: sc.settings.req_not_unlocked,
            use_streaming_api: sc.settings.use_streaming_api,
            ..Default::default()
        };

        for (idx, ev) in sc.events.iter().enumerate() {
            now_ms += ev.advance_sec * 1000;
            let input = match ev.kind.as_str() {
                "FetchTick" => InputEvent::FetchTick,
                "SuspendLogging" => InputEvent::SuspendLogging,
                "ResumeLogging" => InputEvent::ResumeLogging,
                "VehicleSummary" => InputEvent::VehicleSummary {
                    api_state: ev.state.clone().unwrap(),
                    display_name: None,
                },
                "StreamFrame" => InputEvent::StreamFrame(StreamSnapshot {
                    timestamp_ms: now_ms as i64,
                    power_kw: ev.power,
                    ..Default::default()
                }),
                "VehicleData" => InputEvent::VehicleData(Box::new(VehicleDataSnapshot {
                    timestamp_ms: Some(now_ms as i64),
                    odometer_km: ev.odometer,
                    locked: ev.locked.or(Some(true)),
                    sentry_mode: ev.sentry_mode,
                    is_preconditioning: ev.is_preconditioning,
                    is_user_present: ev.is_user_present,
                    climate_keeper_mode: ev.climate_keeper_mode.clone(),
                    doors_open: ev.doors_open.unwrap_or(false),
                    trunk_open: ev.trunk_open.unwrap_or(false),
                    update_status: ev.software_update_status.clone(),
                    download_perc: ev.download_perc,
                    drive: DriveSnapshot {
                        shift_state: ev.shift_state.clone(),
                        speed_kmh: ev.speed,
                        power_kw: ev.power,
                        ..Default::default()
                    },
                    charge: ChargeSnapshot {
                        charging_state: ev.charging_state.clone(),
                        charger_power: ev.charger_power,
                        battery_level: ev.battery_level,
                        ..Default::default()
                    },
                    ..Default::default()
                })),
                other => panic!("unknown event kind {other}"),
            };

            let (next_state, effects) = transition(state, input, now_ms, &settings);
            state = next_state;

            // Simulate DB id assignment when state machine requests StartDrive/StartCharging
            if effects.iter().any(|e| matches!(e, Effect::StartDrive { .. })) {
                state.active_drive_id = Some(42);
            }
            if effects.iter().any(|e| matches!(e, Effect::StartCharging { .. })) {
                state.active_charging_id = Some(99);
            }

            if let Some(ref exp_phase) = ev.expect_state {
                assert_eq!(
                    state.phase,
                    parse_phase(exp_phase),
                    "scenario '{}' step {} failed state check",
                    sc.name,
                    idx
                );
            }

            let names: Vec<&'static str> = effects.iter().map(effect_name).collect();
            if let Some(ref reqs) = ev.expect_effects {
                for r in reqs {
                    assert!(
                        names.contains(&r.as_str()),
                        "scenario '{}' step {} missing effect '{}', got {:?}",
                        sc.name,
                        idx,
                        r,
                        names
                    );
                }
            }
            if let Some(ref forbid) = ev.expect_no_effect {
                assert!(
                    !names.contains(&forbid.as_str()),
                    "scenario '{}' step {} emitted forbidden effect '{}': {:?}",
                    sc.name,
                    idx,
                    forbid,
                    names
                );
            }
        }
    }
}

#[test]
fn anti_vampire_invariant_never_wakes_sleeping_car_on_fetch_tick() {
    let settings = CarSettings::default();
    for phase in [
        VehiclePhase::Start,
        VehiclePhase::Suspended,
        VehiclePhase::Asleep,
        VehiclePhase::Offline,
    ] {
        let mut st = VehicleState::new(0);
        st.phase = phase;
        let (_next, effects) = transition(st, InputEvent::FetchTick, 60_000, &settings);
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::FetchVehicleData)),
            "phase {:?} must NEVER emit FetchVehicleData on FetchTick",
            phase
        );
        assert!(effects.contains(&Effect::PollVehicleSummary));
    }
}

fn make_driving_snapshot(ts_ms: i64, ideal_range_km: f64, shift: Option<&str>) -> VehicleDataSnapshot {
    VehicleDataSnapshot {
        timestamp_ms: Some(ts_ms),
        odometer_km: Some(10_000.0),
        drive: DriveSnapshot {
            timestamp_ms: Some(ts_ms),
            shift_state: shift.map(ToOwned::to_owned),
            speed_kmh: shift.map(|_| 60),
            latitude: Some(37.77),
            longitude: Some(-122.41),
            ..Default::default()
        },
        charge: ChargeSnapshot {
            ideal_battery_range_km: Some(ideal_range_km),
            battery_level: Some(60),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn driving_short_offline_tunnel_resumes_driving_and_reconnects_stream() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut now_ms = 1_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;
    state.stream_connected = true;

    // Enter Driving
    let snap1 = make_driving_snapshot(now_ms as i64, 300.0, Some("D"));
    let (next, effects) = transition(state, InputEvent::VehicleData(Box::new(snap1)), now_ms, &settings);
    state = next;
    assert_eq!(state.phase, VehiclePhase::Driving);
    assert!(effects.iter().any(|e| matches!(e, Effect::StartDrive { .. })));
    state.active_drive_id = Some(77);

    // Go offline (disconnects stream, remembers driving_offline_since_ms & snapshot)
    now_ms += 10_000;
    let (next, effects) = transition(state, InputEvent::VehicleOffline, now_ms, &settings);
    state = next;
    assert_eq!(state.phase, VehiclePhase::Driving);
    assert_eq!(state.driving_offline_since_ms, Some(now_ms as i64));
    assert!(state.last_driving_snapshot.is_some());
    assert!(effects.contains(&Effect::DisconnectStream));
    assert!(!effects.iter().any(|e| matches!(e, Effect::CloseDrive { .. })));

    // Come back online 4 minutes later without gaining > 5 mi range
    now_ms += 4 * 60_000;
    let snap2 = make_driving_snapshot(now_ms as i64, 298.0, Some("D"));
    let (next, effects) = transition(state, InputEvent::VehicleOnline(Box::new(snap2)), now_ms, &settings);
    state = next;
    assert_eq!(state.phase, VehiclePhase::Driving);
    assert_eq!(state.active_drive_id, Some(77));
    assert_eq!(state.driving_offline_since_ms, None);
    assert!(effects.contains(&Effect::ConnectStream));
    assert!(!effects.iter().any(|e| matches!(e, Effect::CloseDrive { .. })));
    assert!(!effects.iter().any(|e| matches!(e, Effect::RecordOfflineCharge { .. })));
}

#[test]
fn driving_offline_for_15_min_closes_drive_while_offline() {
    let settings = CarSettings::default();
    let mut now_ms = 1_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;
    state.stream_connected = true;

    let snap1 = make_driving_snapshot(now_ms as i64, 300.0, Some("D"));
    let (next, _) = transition(state, InputEvent::VehicleData(Box::new(snap1)), now_ms, &settings);
    state = next;
    state.active_drive_id = Some(88);

    // Initial offline
    now_ms += 5_000;
    let (next, effects) = transition(state, InputEvent::VehicleOffline, now_ms, &settings);
    state = next;
    assert_eq!(state.active_drive_id, Some(88));
    assert!(!effects.iter().any(|e| matches!(e, Effect::CloseDrive { .. })));

    // Still offline at exactly 15 min (900_000 ms)
    now_ms += 900_000;
    let (next, effects) = transition(state, InputEvent::VehicleOffline, now_ms, &settings);
    state = next;
    assert_eq!(state.active_drive_id, None);
    assert!(effects.contains(&Effect::CloseDrive { drive_id: 88 }));
}

#[test]
fn driving_offline_with_gained_range_after_5_min_infers_offline_charge() {
    let settings = CarSettings::default();
    let mut now_ms = 1_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;
    state.stream_connected = true;

    let snap1 = make_driving_snapshot(now_ms as i64, 250.0, Some("D"));
    let (next, _) = transition(state, InputEvent::VehicleData(Box::new(snap1.clone())), now_ms, &settings);
    state = next;
    state.active_drive_id = Some(91);

    // Go offline
    now_ms += 5_000;
    let (next, _) = transition(state, InputEvent::VehicleOffline, now_ms, &settings);
    state = next;

    // Boundary check: exactly +5 miles (8.04672 km) after 6 minutes is NOT > 8.04672
    let (boundary_state, boundary_effects) = transition(
        state.clone(),
        InputEvent::VehicleOnline(Box::new(make_driving_snapshot((now_ms + 360_000) as i64, 258.04672, Some("D")))),
        now_ms + 360_000,
        &settings,
    );
    assert_eq!(boundary_state.phase, VehiclePhase::Driving);
    assert!(!boundary_effects.iter().any(|e| matches!(e, Effect::RecordOfflineCharge { .. })));

    // Come back online after 6 min with +15 km (> 8.04672 km) parked
    now_ms += 6 * 60_000;
    let snap2 = make_driving_snapshot(now_ms as i64, 265.0, Some("P"));
    let (next, effects) = transition(state, InputEvent::VehicleOnline(Box::new(snap2.clone())), now_ms, &settings);
    state = next;
    assert_eq!(state.phase, VehiclePhase::Online);
    assert_eq!(state.active_drive_id, None);
    assert!(effects.contains(&Effect::CloseDrive { drive_id: 91 }));
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::RecordOfflineCharge { start_snapshot, end_snapshot }
        if start_snapshot.charge.ideal_battery_range_km == Some(250.0)
            && end_snapshot.charge.ideal_battery_range_km == Some(265.0)
    )));
}

#[test]
fn driving_offline_15_min_without_range_gain_closes_drive_without_offline_charge() {
    let settings = CarSettings::default();
    let mut now_ms = 1_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;
    state.stream_connected = true;

    let snap1 = make_driving_snapshot(now_ms as i64, 250.0, Some("D"));
    let (next, _) = transition(state, InputEvent::VehicleData(Box::new(snap1)), now_ms, &settings);
    state = next;
    state.active_drive_id = Some(92);

    now_ms += 5_000;
    let (next, _) = transition(state, InputEvent::VehicleOffline, now_ms, &settings);
    state = next;

    // 16 min offline, no range gain, comes back online parked
    now_ms += 16 * 60_000;
    let snap2 = make_driving_snapshot(now_ms as i64, 249.0, Some("P"));
    let (next, effects) = transition(state, InputEvent::VehicleOnline(Box::new(snap2)), now_ms, &settings);
    state = next;
    assert_eq!(state.phase, VehiclePhase::Online);
    assert_eq!(state.active_drive_id, None);
    assert!(effects.contains(&Effect::CloseDrive { drive_id: 92 }));
    assert!(!effects.iter().any(|e| matches!(e, Effect::RecordOfflineCharge { .. })));
}
