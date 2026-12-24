use serde::Deserialize;
use tm_core::{
    CarSettings, ChargeSnapshot, DriveSnapshot, Effect, InputEvent, PreOnlineCheck, StreamBlindReason,
    StreamSnapshot, VehicleDataSnapshot, VehiclePhase, VehicleState, transition,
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
        Effect::RecordStreamPosition { .. } => "RecordStreamPosition",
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

#[test]
fn stream_timestamp_does_not_invalidate_vehicle_data_poll() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut now_ms = 1_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Driving;
    state.active_drive_id = Some(55);
    state.stream_connected = true;

    // Stream frame is ahead of the HTTP poll timestamp by 500ms
    let frame = StreamSnapshot {
        timestamp_ms: 2_000_500,
        latitude: Some(31.2305),
        longitude: Some(121.4738),
        speed_kmh: Some(60),
        shift_state: Some("D".to_owned()),
        ..Default::default()
    };
    let (next, effects) = transition(state, InputEvent::StreamFrame(frame), now_ms, &settings);
    state = next;
    assert_eq!(state.last_stream_ts_ms, Some(2_000_500));
    assert!(effects
        .iter()
        .any(|e| matches!(e, Effect::RecordStreamPosition { drive_id: Some(55), .. })));

    // Subsequent vehicle_data poll at 2_000_000 must still be accepted
    now_ms += 15_000;
    let poll = make_driving_snapshot(2_000_000, 290.0, Some("D"));
    let (next, effects) = transition(state, InputEvent::VehicleData(Box::new(poll)), now_ms, &settings);
    assert_eq!(next.phase, VehiclePhase::Driving);
    assert_eq!(next.last_poll_ts_ms, Some(2_000_000));
    assert!(effects
        .iter()
        .any(|e| matches!(e, Effect::RecordPosition { drive_id: Some(55) })));
}

#[test]
fn driving_stream_frame_records_position_and_park_triggers_fetch() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let now_ms = 1_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Driving;
    state.active_drive_id = Some(77);
    state.stream_connected = true;

    let moving = StreamSnapshot {
        timestamp_ms: 1_001_000,
        latitude: Some(31.2304),
        longitude: Some(121.4737),
        speed_kmh: Some(45),
        shift_state: Some("D".to_owned()),
        ..Default::default()
    };
    let (state, effects) = transition(state, InputEvent::StreamFrame(moving), now_ms, &settings);
    assert!(effects
        .iter()
        .any(|e| matches!(e, Effect::RecordStreamPosition { drive_id: Some(77), .. })));
    assert!(!effects.contains(&Effect::FetchVehicleData));

    let parked = StreamSnapshot {
        timestamp_ms: 1_002_000,
        latitude: Some(31.2309),
        longitude: Some(121.4740),
        speed_kmh: Some(0),
        shift_state: Some("P".to_owned()),
        ..Default::default()
    };
    let (_state, effects) = transition(state, InputEvent::StreamFrame(parked), now_ms + 1000, &settings);
    assert!(effects.contains(&Effect::FetchVehicleData));
    assert!(effects.contains(&Effect::BroadcastSummary));
}

#[test]
fn suspended_stream_frame_wakes_on_drive_or_power() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let now_ms = 2_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Suspended;
    state.stream_connected = true;
    state.last_poll_ts_ms = Some(1_900_000);

    // Non-zero power while suspended in P wakes immediately to Online and fetches vehicle_data
    let awake_power = StreamSnapshot {
        timestamp_ms: 2_000_000,
        shift_state: Some("P".to_owned()),
        power_kw: Some(2),
        ..Default::default()
    };
    let (state2, effects2) = transition(
        state.clone(),
        InputEvent::StreamFrame(awake_power),
        now_ms,
        &settings,
    );
    assert_eq!(state2.phase, VehiclePhase::Online);
    assert!(effects2.contains(&Effect::FetchVehicleData));

    // Shifting to D while suspended starts Driving immediately with initial_frame and polls vehicle_data
    let shift_d = StreamSnapshot {
        timestamp_ms: 2_000_500,
        shift_state: Some("D".to_owned()),
        latitude: Some(31.2304),
        longitude: Some(121.4737),
        ..Default::default()
    };
    let (state3, effects3) = transition(state, InputEvent::StreamFrame(shift_d), now_ms, &settings);
    assert_eq!(state3.phase, VehiclePhase::Driving);
    assert!(effects3.iter().any(|e| matches!(
        e,
        Effect::StartDrive {
            ts_ms: Some(2_000_500),
            initial_frame: Some(_)
        }
    )));
    assert!(effects3.contains(&Effect::FetchVehicleData));
}

#[test]
fn start_to_online_parked_records_initial_position() {
    let settings = CarSettings::default();
    let now_ms = 500_000u64;
    let state = VehicleState::new(now_ms);
    let snap = make_driving_snapshot(now_ms as i64, 300.0, None);

    let (next, effects) = transition(state, InputEvent::VehicleData(Box::new(snap)), now_ms, &settings);
    assert_eq!(next.phase, VehiclePhase::Online);
    assert!(effects.contains(&Effect::RecordPosition { drive_id: None }));
    assert!(effects.contains(&Effect::FlushPositions));
    assert!(effects.contains(&Effect::ConnectStream));
}

#[test]
fn online_stream_shift_starts_drive_and_moving_none_shift_does_not_park() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let now_ms = 3_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;

    let d_frame = StreamSnapshot {
        timestamp_ms: 3_000_100,
        shift_state: Some("D".to_owned()),
        latitude: Some(31.23),
        longitude: Some(121.47),
        speed_kmh: Some(15),
        ..Default::default()
    };
    let (mut state, effects) = transition(state, InputEvent::StreamFrame(d_frame), now_ms, &settings);
    assert_eq!(state.phase, VehiclePhase::Driving);
    assert_eq!(state.newest_drive_pos_ts_ms, Some(3_000_100));
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::StartDrive {
            ts_ms: Some(3_000_100),
            initial_frame: Some(_)
        }
    )));
    state.active_drive_id = Some(88);

    // Moving frame with shift_state: None still records position without triggering park poll
    let moving_none = StreamSnapshot {
        timestamp_ms: 3_001_000,
        shift_state: None,
        speed_kmh: Some(40),
        latitude: Some(31.235),
        longitude: Some(121.475),
        ..Default::default()
    };
    let (state2, effects2) = transition(
        state,
        InputEvent::StreamFrame(moving_none),
        now_ms + 900,
        &settings,
    );
    assert_eq!(state2.newest_drive_pos_ts_ms, Some(3_001_000));
    assert!(effects2
        .iter()
        .any(|e| matches!(e, Effect::RecordStreamPosition { drive_id: Some(88), .. })));
    assert!(!effects2.contains(&Effect::FetchVehicleData));
}

#[test]
fn stale_park_poll_does_not_close_drive_before_newest_stream_frame() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let now_ms = 4_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Driving;
    state.active_drive_id = Some(99);
    state.newest_drive_pos_ts_ms = Some(4_005_000);

    let stale_park = make_driving_snapshot(4_002_000, 300.0, None);
    let (state2, effects2) = transition(
        state,
        InputEvent::VehicleData(Box::new(stale_park)),
        now_ms,
        &settings,
    );
    assert_eq!(state2.phase, VehiclePhase::Driving);
    assert_eq!(state2.active_drive_id, Some(99));
    assert!(!effects2.iter().any(|e| matches!(e, Effect::CloseDrive { .. })));

    let fresh_park = make_driving_snapshot(4_006_000, 300.0, Some("P"));
    let (state3, effects3) = transition(
        state2,
        InputEvent::VehicleData(Box::new(fresh_park)),
        now_ms + 6_000,
        &settings,
    );
    assert_eq!(state3.phase, VehiclePhase::Online);
    assert_eq!(state3.newest_drive_pos_ts_ms, None);
    assert!(effects3
        .iter()
        .any(|e| matches!(e, Effect::CloseDrive { drive_id: 99 })));
}

#[test]
fn retry_after_suppresses_fetch_tick_until_deadline() {
    let settings = CarSettings::default();
    let now_ms = 10_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;

    let (state, effects) = transition(
        state,
        InputEvent::ApiError {
            retry_after_sec: Some(120),
            in_service: false,
            unauthorized: false,
        },
        now_ms,
        &settings,
    );
    assert_eq!(state.retry_after_until_ms, Some(now_ms + 120_000));
    assert!(effects.contains(&Effect::ScheduleFetch { after_ms: 120_000 }));

    let (state2, effects2) = transition(state, InputEvent::FetchTick, now_ms + 30_000, &settings);
    assert!(!effects2.contains(&Effect::FetchVehicleData));
    assert!(!effects2.contains(&Effect::PollVehicleSummary));
    assert!(effects2.contains(&Effect::ScheduleFetch { after_ms: 90_000 }));

    let (state3, effects3) = transition(state2, InputEvent::FetchTick, now_ms + 120_001, &settings);
    assert_eq!(state3.retry_after_until_ms, None);
    assert!(effects3.contains(&Effect::FetchVehicleData));
}

#[test]
fn stream_connected_and_stopped_events_update_flag_cleanly() {
    let settings = CarSettings::default();
    let now_ms = 1_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Asleep;
    state.pre_online_check = PreOnlineCheck::Probing;

    let (state, _) = transition(state, InputEvent::StreamConnected, now_ms, &settings);
    assert!(state.stream_connected);

    let (state, _) = transition(state, InputEvent::StreamStopped, now_ms + 500, &settings);
    assert!(!state.stream_connected);
    assert_eq!(state.pre_online_check, PreOnlineCheck::Idle);
}

#[test]
fn suppress_stream_charge_detect_prevents_parked_negative_power_loop() {
    let settings = CarSettings::default();
    let now_ms = 5_000_000u64;
    let mut state = VehicleState::new(now_ms);
    state.phase = VehiclePhase::Online;

    // Non-charging negative power (e.g. battery conditioning / measurement noise) sets suppress flag
    let mut snap = make_driving_snapshot(now_ms as i64, 300.0, None);
    snap.drive.power_kw = Some(-1);
    let (state, _) = transition(state, InputEvent::VehicleData(Box::new(snap)), now_ms, &settings);
    assert!(state.suppress_stream_charge_detect);

    let neg_stream = StreamSnapshot {
        timestamp_ms: now_ms as i64 + 2_000,
        shift_state: None,
        power_kw: Some(-1),
        ..Default::default()
    };
    let (state2, effects2) = transition(
        state,
        InputEvent::StreamFrame(neg_stream),
        now_ms + 2_000,
        &settings,
    );
    assert!(!effects2.contains(&Effect::FetchVehicleData));

    let zero_stream = StreamSnapshot {
        timestamp_ms: now_ms as i64 + 4_000,
        shift_state: None,
        power_kw: Some(0),
        ..Default::default()
    };
    let (state3, _) = transition(
        state2,
        InputEvent::StreamFrame(zero_stream),
        now_ms + 4_000,
        &settings,
    );
    assert!(!state3.suppress_stream_charge_detect);
}

#[test]
fn haversine_and_unit_helpers_are_accurate() {
    use tm_core::units::{haversine_meters, miles_to_km, mph_to_kmh, round_1, round_2};
    let dist = haversine_meters(31.2304, 121.4737, 31.2304, 121.4842);
    assert!((dist - 999.0).abs() < 20.0);
    assert!((miles_to_km(100.0) - 160.9344).abs() < 1e-6);
    assert!((mph_to_kmh(60.0) - 96.56064).abs() < 1e-6);
    assert_eq!(round_1(12.34), 12.3);
    assert_eq!(round_2(12.345), 12.35);
}

#[test]
fn anti_wakeup_online_stale_summary_never_loops_fetch_vehicle_data() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Online;
    let (_next, effects) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert!(!effects.contains(&Effect::FetchVehicleData));
    assert!(effects.contains(&Effect::ScheduleFetch { after_ms: 30_000 }));
}

#[test]
fn anti_wakeup_unconditional_disconnect_stream_on_sleep_or_charge() {
    let settings = CarSettings::default();
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Suspended;
    state.stream_connected = false;
    let (next, effects) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "asleep".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert_eq!(next.phase, VehiclePhase::Asleep);
    assert!(effects.contains(&Effect::DisconnectStream));
}

#[test]
fn anti_wakeup_start_online_probes_stream_first_when_streaming_enabled() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let state = VehicleState::new(1_000);
    let (next, effects) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert_eq!(next.phase, VehiclePhase::Offline);
    assert_eq!(next.pre_online_check, PreOnlineCheck::Probing);
    assert!(effects.contains(&Effect::ConnectStream));
    assert!(!effects.contains(&Effect::FetchVehicleData));
    assert!(!effects
        .iter()
        .any(|e| matches!(e, Effect::RecordDbState { .. })));
}

#[test]
fn anti_wakeup_startup_adopted_drive_closes_on_asleep_and_resumes_when_driving() {
    let settings = CarSettings {
        use_streaming_api: false,
        ..Default::default()
    };
    let mut asleep_boot = VehicleState::new(1_000);
    asleep_boot.phase = VehiclePhase::Start;
    asleep_boot.active_drive_id = Some(404);
    let (s_asleep, eff_asleep) = transition(
        asleep_boot,
        InputEvent::VehicleSummary {
            api_state: "asleep".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert_eq!(s_asleep.phase, VehiclePhase::Asleep);
    assert_eq!(s_asleep.active_drive_id, None);
    assert!(eff_asleep.contains(&Effect::CloseDrive { drive_id: 404 }));
    assert!(!eff_asleep.contains(&Effect::FetchVehicleData));

    let mut driving_boot = VehicleState::new(1_000);
    driving_boot.phase = VehiclePhase::Start;
    driving_boot.active_drive_id = Some(405);
    let snap = make_driving_snapshot(2_000, 300.0, Some("D"));
    let (s_drive, eff_drive) = transition(
        driving_boot,
        InputEvent::VehicleData(Box::new(snap)),
        2_000,
        &settings,
    );
    assert_eq!(s_drive.phase, VehiclePhase::Driving);
    assert_eq!(s_drive.active_drive_id, Some(405));
    assert!(eff_drive.contains(&Effect::RecordPosition {
        drive_id: Some(405)
    }));
    assert!(!eff_drive
        .iter()
        .any(|e| matches!(e, Effect::StartDrive { .. })));
}

#[test]
fn anti_wakeup_incomplete_vehicle_data_and_updating_asleep_and_charge_reconnect() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Offline;
    state.pre_online_check = PreOnlineCheck::ConfirmedReal;
    let (s1, e1) = transition(state, InputEvent::IncompleteVehicleData, 2_000, &settings);
    assert_eq!(s1.pre_online_check, PreOnlineCheck::Idle);
    assert!(e1.contains(&Effect::DisconnectStream));
    assert!(e1.contains(&Effect::ScheduleFetch { after_ms: 30_000 }));

    let mut upd = VehicleState::new(1_000);
    upd.phase = VehiclePhase::Updating;
    let (s_upd, e_upd) = transition(
        upd,
        InputEvent::VehicleSummary {
            api_state: "asleep".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert_eq!(s_upd.phase, VehiclePhase::Asleep);
    assert!(e_upd.contains(&Effect::DisconnectStream));

    let mut chg = VehicleState::new(1_000);
    chg.phase = VehiclePhase::Charging;
    chg.active_charging_id = Some(7);
    let done = make_driving_snapshot(5_000, 320.0, None);
    let (s_online, e_online) = transition(
        chg,
        InputEvent::VehicleData(Box::new(done)),
        5_000,
        &settings,
    );
    assert_eq!(s_online.phase, VehiclePhase::Online);
    assert!(e_online.contains(&Effect::ConnectStream));
}

#[test]
fn anti_wakeup_suspended_ignores_suppressed_negative_power_and_honors_retry_after() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(10_000);
    state.phase = VehiclePhase::Suspended;
    state.suppress_stream_charge_detect = true;
    state.retry_after_until_ms = Some(60_000);

    let (s1, e1) = transition(
        state,
        InputEvent::StreamFrame(StreamSnapshot {
            timestamp_ms: 20_000,
            power_kw: Some(-1),
            ..Default::default()
        }),
        20_000,
        &settings,
    );
    assert_eq!(s1.phase, VehiclePhase::Suspended);
    assert!(!e1.contains(&Effect::FetchVehicleData));

    // Even a positive usage power frame while Retry-After is active defers FetchVehicleData
    let (s2, e2) = transition(
        s1,
        InputEvent::StreamFrame(StreamSnapshot {
            timestamp_ms: 25_000,
            power_kw: Some(3),
            ..Default::default()
        }),
        25_000,
        &settings,
    );
    assert_eq!(s2.phase, VehiclePhase::Online);
    assert!(!e2.contains(&Effect::FetchVehicleData));
    assert!(e2.contains(&Effect::ScheduleFetch { after_ms: 35_000 }));
}

#[test]
fn anti_wakeup_stream_inactive_in_suspended_honors_retry_after() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(10_000);
    state.phase = VehiclePhase::Suspended;
    state.retry_after_until_ms = Some(60_000);

    let (s1, e1) = transition(state, InputEvent::StreamInactive, 20_000, &settings);
    assert_eq!(s1.phase, VehiclePhase::Suspended);
    assert!(!e1.contains(&Effect::PollVehicleSummary));
    assert!(!e1.contains(&Effect::FetchVehicleData));
    assert!(e1.contains(&Effect::ScheduleFetch { after_ms: 40_000 }));
}

#[test]
fn offline_charge_start_snapshot_clamped_not_before_newest_drive_stream_ts() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(0);
    state.phase = VehiclePhase::Driving;
    state.active_drive_id = Some(99);
    state.driving_offline_polls = 1;
    state.driving_offline_since_ms = Some(100_000);
    state.last_stream_ts_ms = Some(500_000);

    let mut older_poll = make_driving_snapshot(10_000, 200.0, Some("P"));
    older_poll.charge.timestamp_ms = Some(10_000);
    state.last_driving_snapshot = Some(Box::new(older_poll));

    let mut end_poll = make_driving_snapshot(450_000, 260.0, Some("P"));
    end_poll.charge.timestamp_ms = Some(450_000);

    let (_s, effects) = transition(
        state,
        InputEvent::VehicleData(Box::new(end_poll)),
        450_000,
        &settings,
    );

    let rec = effects
        .iter()
        .find_map(|e| match e {
            Effect::RecordOfflineCharge { start_snapshot, .. } => Some(start_snapshot),
            _ => None,
        })
        .expect("expected RecordOfflineCharge effect");
    assert_eq!(rec.timestamp_ms, Some(500_000));
    assert_eq!(rec.charge.timestamp_ms, Some(500_000));
}

#[test]
fn anti_wakeup_probing_does_not_wake_car_on_control_hello_without_telemetry_frame() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let state = VehicleState::new(1_000);
    let (s1, eff1) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert_eq!(s1.pre_online_check, PreOnlineCheck::Probing);
    assert!(eff1.contains(&Effect::ConnectStream));

    // `control:hello` emits StreamConnected, NOT a real vehicle telemetry frame
    let (s2, _) = transition(s1, InputEvent::StreamConnected, 2_500, &settings);
    assert!(s2.stream_connected);

    // Next PollVehicleSummary while still Probing MUST NOT emit FetchVehicleData!
    let (s3, eff3) = transition(
        s2,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        32_500,
        &settings,
    );
    assert_eq!(s3.pre_online_check, PreOnlineCheck::Probing);
    assert!(!eff3.contains(&Effect::FetchVehicleData));

    // Only a StreamFrame with `power_kw.is_some()` confirms real wakeup
    let (s4, eff4) = transition(
        s3,
        InputEvent::StreamFrame(StreamSnapshot {
            timestamp_ms: 33_000,
            power_kw: Some(0),
            ..Default::default()
        }),
        33_000,
        &settings,
    );
    assert_eq!(s4.pre_online_check, PreOnlineCheck::ConfirmedReal);
    assert!(eff4.contains(&Effect::FetchVehicleData));
}

#[test]
fn charging_offline_times_out_after_30_minutes_instead_of_infinite_10s_polling() {
    let settings = CarSettings::default();
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Charging;
    state.active_charging_id = Some(88);

    // At t=10s offline -> stays Charging and schedules 10s recheck
    let (s1, eff1) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "offline".to_owned(),
            display_name: None,
        },
        10_000,
        &settings,
    );
    assert_eq!(s1.phase, VehiclePhase::Charging);
    assert!(eff1.contains(&Effect::ScheduleFetch { after_ms: 10_000 }));

    // After 30m + 1s offline -> finalizes charge and transitions to Offline
    let (s2, eff2) = transition(
        s1,
        InputEvent::VehicleSummary {
            api_state: "offline".to_owned(),
            display_name: None,
        },
        10_000 + 30 * 60_000 + 1_000,
        &settings,
    );
    assert_eq!(s2.phase, VehiclePhase::Offline);
    assert!(eff2.contains(&Effect::CompleteCharging { charging_id: 88 }));
}


#[test]
fn stream_blind_and_silence_prevent_missing_drives_in_suspended_phase_upstream_6106() {
    use tm_core::StreamBlindReason;

    let settings = CarSettings {
        suspend_min: 21,
        use_streaming_api: true,
        ..Default::default()
    };

    let mut state = VehicleState::new(0);
    state.phase = VehiclePhase::Suspended;
    state.stream_active = true;
    state.stream_connected = true;
    state.stream_heard_at_ms = Some(0);
    assert!(state.is_stream_reliable());

    // 1. Before suspend_min silence (at 10 min): FetchTick notices no silence yet; online summary trusts stream
    let (s1, eff1) = transition(state, InputEvent::FetchTick, 10 * 60_000, &settings);
    assert!(s1.is_stream_reliable());
    assert!(eff1.contains(&Effect::PollVehicleSummary));
    let (s2, eff2) = transition(
        s1,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        10 * 60_000,
        &settings,
    );
    assert!(!eff2.contains(&Effect::FetchVehicleData));

    // 2. After suspend_min (21 min) without valid frame: FetchTick marks stream Silent -> online summary fetches vehicle_data!
    let (s3, _) = transition(s2, InputEvent::FetchTick, 21 * 60_000, &settings);
    assert_eq!(s3.stream_blind, Some(StreamBlindReason::Silent));
    assert!(!s3.is_stream_reliable());
    let (s4, eff4) = transition(
        s3,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        21 * 60_000,
        &settings,
    );
    assert!(eff4.contains(&Effect::FetchVehicleData));

    // 3. Reconnecting WS alone does NOT clear Silent/TooManyDisconnects/Garbled/TokensExpired; only a valid StreamFrame does!
    let (s5, _) = transition(s4, InputEvent::StreamConnected, 21 * 60_000 + 1_000, &settings);
    assert_eq!(s5.stream_blind, Some(StreamBlindReason::Silent));
    let (s6, _) = transition(
        s5,
        InputEvent::StreamBlind(StreamBlindReason::Connection),
        21 * 60_000 + 2_000,
        &settings,
    );
    assert_eq!(
        s6.stream_blind,
        Some(StreamBlindReason::Silent),
        "connection failure must not overwrite stronger silence/proof"
    );

    let (s7, _) = transition(
        s6,
        InputEvent::StreamFrame(StreamSnapshot {
            timestamp_ms: 21 * 60_000 + 3_000,
            power_kw: Some(0),
            ..Default::default()
        }),
        21 * 60_000 + 3_000,
        &settings,
    );
    assert_eq!(s7.stream_blind, None);
    assert!(s7.is_stream_reliable());
}

#[test]
fn in_service_stops_stream_so_online_return_reconnects_upstream_5742() {
    let settings = CarSettings::default();
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Driving;
    state.active_drive_id = Some(42);
    state.stream_active = true;
    state.stream_connected = true;
    state.stream_heard_at_ms = Some(1_000);

    let (s1, eff1) = transition(
        state,
        InputEvent::ApiError {
            retry_after_sec: None,
            in_service: true,
            unauthorized: false,
        },
        5_000,
        &settings,
    );
    assert_eq!(s1.phase, VehiclePhase::Start);
    assert!(!s1.stream_active);
    assert!(!s1.stream_connected);
    assert!(s1.stream_heard_at_ms.is_none());
    assert!(eff1.contains(&Effect::CloseDrive { drive_id: 42 }));
    assert!(eff1.contains(&Effect::DisconnectStream));

    // When vehicle returns online, Start transitions to probing with a fresh ConnectStream
    let (s2, eff2) = transition(
        s1,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        65_000,
        &settings,
    );
    assert!(s2.stream_active);
    assert!(eff2.contains(&Effect::ConnectStream));
}

#[test]
fn parked_poll_with_missing_timestamp_closes_drive_instead_of_looping() {
    let settings = CarSettings::default();
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Driving;
    state.active_drive_id = Some(77);
    state.newest_drive_pos_ts_ms = Some(10_000);

    let parked = VehicleDataSnapshot {
        timestamp_ms: None,
        drive: DriveSnapshot {
            shift_state: Some("P".to_owned()),
            ..Default::default()
        },
        ..Default::default()
    };

    let (s1, eff1) = transition(state, InputEvent::VehicleData(Box::new(parked)), 12_000, &settings);
    assert_eq!(s1.phase, VehiclePhase::Online);
    assert!(eff1.contains(&Effect::CloseDrive { drive_id: 77 }));
}

#[test]
fn probing_falls_back_to_fetch_vehicle_data_on_stream_blind() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Start;
    let (s1, eff1) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert_eq!(s1.phase, VehiclePhase::Offline);
    assert!(eff1.contains(&Effect::ConnectStream));

    let (s2, _) = transition(s1, InputEvent::StreamBlind(StreamBlindReason::Connection), 3_000, &settings);
    let (_, eff3) = transition(
        s2,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        4_000,
        &settings,
    );
    assert!(eff3.contains(&Effect::FetchVehicleData));
}

#[test]
fn startup_adopted_active_drive_skips_probing_and_fetches_data() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Start;
    state.active_drive_id = Some(42);
    let (_, eff) = transition(
        state,
        InputEvent::VehicleSummary {
            api_state: "online".to_owned(),
            display_name: None,
        },
        2_000,
        &settings,
    );
    assert!(eff.contains(&Effect::FetchVehicleData));
}

#[test]
fn stale_stream_frame_does_not_clear_stream_blind_or_update_ts() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Driving;
    state.last_stream_ts_ms = Some(50_000);
    state.stream_blind = Some(StreamBlindReason::Connection);

    let stale = StreamSnapshot {
        timestamp_ms: 40_000,
        speed_kmh: Some(80),
        ..Default::default()
    };
    let (s1, eff) = transition(state, InputEvent::StreamFrame(stale), 60_000, &settings);
    assert_eq!(s1.last_stream_ts_ms, Some(50_000));
    assert_eq!(s1.stream_blind, Some(StreamBlindReason::Connection));
    assert!(eff.is_empty());
}

#[test]
fn delayed_stream_frame_older_than_poll_does_not_clear_stream_blind() {
    let settings = CarSettings {
        use_streaming_api: true,
        ..Default::default()
    };
    let mut state = VehicleState::new(1_000);
    state.phase = VehiclePhase::Online;
    state.last_poll_ts_ms = Some(50_000);
    state.last_stream_ts_ms = Some(30_000);
    state.stream_blind = Some(StreamBlindReason::Connection);

    let delayed = StreamSnapshot {
        timestamp_ms: 40_000,
        shift_state: Some("D".to_owned()),
        ..Default::default()
    };
    let (s1, eff) = transition(state, InputEvent::StreamFrame(delayed), 60_000, &settings);
    assert_eq!(s1.last_stream_ts_ms, Some(30_000));
    assert_eq!(s1.stream_blind, Some(StreamBlindReason::Connection));
    assert_eq!(s1.phase, VehiclePhase::Online);
    assert!(eff.is_empty());
}
