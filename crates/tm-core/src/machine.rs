use crate::types::{
    ASLEEP_INTERVAL_SEC, CHARGING_INTERVAL_SEC, CarSettings, DEFAULT_INTERVAL_SEC, DRIVE_TIMEOUT_MIN,
    DRIVING_INTERVAL_MS, DbStateKind, Effect, Effects, InputEvent, MonoMs, ONLINE_INTERVAL_SEC,
    PreOnlineCheck, STREAMING_IDLE_MIN, STREAMING_SUSPEND_MIN, VehicleDataSnapshot, VehiclePhase,
    VehicleState,
};

pub struct VehicleMachine;

impl VehicleMachine {
    pub fn step(
        state: VehicleState,
        event: InputEvent,
        now_ms: MonoMs,
        settings: &CarSettings,
    ) -> (VehicleState, Effects) {
        transition(state, event, now_ms, settings)
    }
}

/// Pure, deterministic, zero-I/O state transition function aligned with upstream
/// Issue #5921 Detection Core.
///
/// Anti-Vampire-Drain invariant:
/// `Effect::FetchVehicleData` is NEVER emitted on `FetchTick` while in `Start`,
/// `Suspended`, `Asleep`, or `Offline`. Only non-waking `PollVehicleSummary` is emitted.
pub fn transition(
    mut state: VehicleState,
    event: InputEvent,
    now_ms: MonoMs,
    settings: &CarSettings,
) -> (VehicleState, Effects) {
    let mut effects = Effects::new();

    match event {
        InputEvent::FetchTick => match state.phase {
            VehiclePhase::Online
            | VehiclePhase::Driving
            | VehiclePhase::Charging
            | VehiclePhase::Updating => {
                effects.push(Effect::FetchVehicleData);
            }
            VehiclePhase::Start
            | VehiclePhase::Suspended
            | VehiclePhase::Asleep
            | VehiclePhase::Offline => {
                // Hard anti-vampire rule: never call vehicle_data while sleeping/suspended/starting.
                effects.push(Effect::PollVehicleSummary);
            }
        },

        InputEvent::StorePositionTick => {
            if matches!(state.phase, VehiclePhase::Online | VehiclePhase::Charging) {
                effects.push(Effect::RecordPosition { drive_id: None });
            }
        }

        InputEvent::SuspendLogging => match state.phase {
            VehiclePhase::Asleep | VehiclePhase::Offline | VehiclePhase::Suspended => {}
            VehiclePhase::Driving | VehiclePhase::Charging | VehiclePhase::Updating => {
                // Cannot suspend while actively driving, charging, or updating.
            }
            VehiclePhase::Start | VehiclePhase::Online => {
                state.phase = VehiclePhase::Suspended;
                state.state_started_ms = now_ms;
                let suspend_sec = if settings.use_streaming_api && state.stream_connected {
                    STREAMING_SUSPEND_MIN as u64 * 60
                } else {
                    settings.suspend_min.max(1) as u64 * 60
                };
                effects.push(Effect::RecordPosition { drive_id: None });
                effects.push(Effect::FlushPositions);
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch {
                    after_ms: suspend_sec * 1000,
                });
            }
        },

        InputEvent::ResumeLogging => match state.phase {
            VehiclePhase::Suspended => {
                state.phase = VehiclePhase::Online;
                state.last_used_ms = now_ms;
                state.state_started_ms = now_ms;
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch { after_ms: 1000 });
            }
            VehiclePhase::Asleep | VehiclePhase::Offline => {
                state.asleep_interval_sec = 1;
                effects.push(Effect::PollVehicleSummary);
            }
            _ => {
                state.last_used_ms = now_ms;
            }
        },

        InputEvent::DriveStarted { drive_id } => {
            state.active_drive_id = Some(drive_id);
        }

        InputEvent::ChargingStarted { charging_id } => {
            state.active_charging_id = Some(charging_id);
        }

        InputEvent::UpdateStarted { update_id } => {
            state.active_update_id = Some(update_id);
        }

        InputEvent::StreamInactive => {
            state.stream_connected = false;
            if matches!(state.phase, VehiclePhase::Asleep | VehiclePhase::Offline) {
                state.pre_online_check = PreOnlineCheck::Idle;
            }
        }

        InputEvent::StreamFrame(frame) => {
            if let Some(ts) = state.last_payload_ts_ms
                && frame.timestamp_ms < ts
            {
                return (state, effects);
            }
            state.last_payload_ts_ms = Some(frame.timestamp_ms);

            match state.phase {
                VehiclePhase::Asleep | VehiclePhase::Offline => {
                    if matches!(
                        state.pre_online_check,
                        PreOnlineCheck::Probing | PreOnlineCheck::ConfirmedFake
                    ) {
                        if frame.power_kw.is_some() {
                            // Genuine wakeup confirmed by numeric power reading!
                            state.pre_online_check = PreOnlineCheck::ConfirmedReal;
                            effects.push(Effect::FetchVehicleData);
                        } else {
                            // Subsystem fake wakeup check (power is None).
                            state.pre_online_check = PreOnlineCheck::ConfirmedFake;
                        }
                    }
                }
                VehiclePhase::Driving => {
                    state.last_used_ms = now_ms;
                    if frame.latitude.is_some() && frame.longitude.is_some() {
                        effects.push(Effect::RecordPosition {
                            drive_id: state.active_drive_id,
                        });
                    }
                    effects.push(Effect::BroadcastSummary);
                }
                VehiclePhase::Online => {
                    if frame
                        .shift_state
                        .as_deref()
                        .is_some_and(|s| matches!(s, "D" | "N" | "R"))
                    {
                        state.last_used_ms = now_ms;
                        effects.push(Effect::FetchVehicleData);
                    }
                    effects.push(Effect::BroadcastSummary);
                }
                _ => {}
            }
        }

        InputEvent::ApiError {
            retry_after_sec,
            in_service,
            unauthorized,
        } => {
            if unauthorized {
                state.healthy = false;
                effects.push(Effect::BroadcastSummary);
                return (state, effects);
            }
            if in_service {
                if state.phase == VehiclePhase::Driving
                    && let Some(did) = state.active_drive_id.take()
                {
                    effects.push(Effect::FlushPositions);
                    effects.push(Effect::CloseDrive { drive_id: did });
                    effects.push(Effect::DisconnectStream);
                    state.phase = VehiclePhase::Start;
                    state.stream_connected = false;
                    state.driving_offline_polls = 0;
                    state.driving_offline_since_ms = None;
                    state.last_driving_snapshot = None;
                    effects.push(Effect::BroadcastSummary);
                }
                effects.push(Effect::ScheduleFetch {
                    after_ms: ONLINE_INTERVAL_SEC * 1000,
                });
                return (state, effects);
            }
            if let Some(sec) = retry_after_sec {
                effects.push(Effect::ScheduleFetch {
                    after_ms: sec * 1000,
                });
                return (state, effects);
            }
            let wait_sec = match state.phase {
                VehiclePhase::Driving => 10,
                VehiclePhase::Charging => 15,
                VehiclePhase::Online => 20,
                _ => 30,
            };
            effects.push(Effect::ScheduleFetch {
                after_ms: wait_sec * 1000,
            });
        }

        InputEvent::VehicleSummary { api_state, .. } => {
            state.healthy = true;
            match api_state.as_str() {
                "asleep" => {
                    handle_asleep_or_offline(&mut state, VehiclePhase::Asleep, DbStateKind::Asleep, now_ms, &mut effects);
                }
                "offline" => {
                    if state.phase == VehiclePhase::Driving {
                        handle_driving_offline(&mut state, now_ms, &mut effects);
                    } else {
                        handle_asleep_or_offline(&mut state, VehiclePhase::Offline, DbStateKind::Offline, now_ms, &mut effects);
                    }
                }
                "online" => match state.phase {
                    VehiclePhase::Asleep | VehiclePhase::Offline => {
                        if settings.use_streaming_api {
                            match state.pre_online_check {
                                PreOnlineCheck::Idle => {
                                    state.pre_online_check = PreOnlineCheck::Probing;
                                    state.stream_connected = true;
                                    effects.push(Effect::ConnectStream);
                                    effects.push(Effect::ScheduleFetch {
                                        after_ms: ASLEEP_INTERVAL_SEC * 1000,
                                    });
                                }
                                PreOnlineCheck::Probing => {
                                    // Stream connected for 30s with no frame -> allow real check.
                                    state.pre_online_check = PreOnlineCheck::ConfirmedReal;
                                    effects.push(Effect::FetchVehicleData);
                                }
                                PreOnlineCheck::ConfirmedFake => {
                                    effects.push(Effect::ScheduleFetch {
                                        after_ms: ASLEEP_INTERVAL_SEC * 1000,
                                    });
                                }
                                PreOnlineCheck::ConfirmedReal => {
                                    effects.push(Effect::FetchVehicleData);
                                }
                            }
                        } else {
                            effects.push(Effect::FetchVehicleData);
                        }
                    }
                    VehiclePhase::Suspended => {
                        // Still online when suspended timer woke: check activity via FetchVehicleData only if non-streaming,
                        // or keep suspended polling interval.
                        if settings.use_streaming_api && !state.stream_connected {
                            state.stream_connected = true;
                            effects.push(Effect::ConnectStream);
                        }
                        let suspend_sec = settings.suspend_min.max(1) as u64 * 60;
                        effects.push(Effect::ScheduleFetch {
                            after_ms: suspend_sec * 1000,
                        });
                    }
                    VehiclePhase::Start => {
                        effects.push(Effect::FetchVehicleData);
                    }
                    VehiclePhase::Online
                    | VehiclePhase::Driving
                    | VehiclePhase::Charging
                    | VehiclePhase::Updating => {
                        effects.push(Effect::FetchVehicleData);
                    }
                },
                _ => {
                    effects.push(Effect::ScheduleFetch {
                        after_ms: DEFAULT_INTERVAL_SEC * 1000,
                    });
                }
            }
        }

        InputEvent::VehicleOffline => {
            state.healthy = true;
            if state.phase == VehiclePhase::Driving {
                handle_driving_offline(&mut state, now_ms, &mut effects);
            } else {
                handle_asleep_or_offline(
                    &mut state,
                    VehiclePhase::Offline,
                    DbStateKind::Offline,
                    now_ms,
                    &mut effects,
                );
            }
        }

        InputEvent::VehicleOnline(data) | InputEvent::VehicleData(data) => {
            process_vehicle_data(&mut state, &data, now_ms, settings, &mut effects);
        }
    }

    (state, effects)
}

fn handle_driving_offline(state: &mut VehicleState, now_ms: MonoMs, effects: &mut Effects) {
    state.pre_online_check = PreOnlineCheck::Idle;
    if state.stream_connected {
        state.stream_connected = false;
        effects.push(Effect::DisconnectStream);
    }
    if state.driving_offline_since_ms.is_none() {
        state.driving_offline_since_ms = Some(now_ms as i64);
    }
    state.last_used_ms = now_ms;

    let offline_since = state.driving_offline_since_ms.unwrap_or(now_ms as i64).max(0) as u64;
    let elapsed_ms = now_ms.saturating_sub(offline_since);

    if elapsed_ms >= (DRIVE_TIMEOUT_MIN as u64) * 60_000 {
        if let Some(did) = state.active_drive_id.take() {
            effects.push(Effect::FlushPositions);
            effects.push(Effect::CloseDrive { drive_id: did });
            effects.push(Effect::BroadcastSummary);
        }
        effects.push(Effect::ScheduleFetch { after_ms: 30_000 });
        return;
    }

    if state.driving_offline_polls < 15 {
        state.driving_offline_polls += 1;
        effects.push(Effect::ScheduleFetch { after_ms: 5_000 });
    } else {
        effects.push(Effect::ScheduleFetch { after_ms: 30_000 });
    }
}

fn process_vehicle_data(
    state: &mut VehicleState,
    data: &VehicleDataSnapshot,
    now_ms: MonoMs,
    settings: &CarSettings,
    effects: &mut Effects,
) {
    state.healthy = true;
    if let (Some(ts), Some(last_ts)) = (data.timestamp_ms, state.last_payload_ts_ms)
        && ts < last_ts
    {
        effects.push(Effect::ScheduleFetch { after_ms: 0 });
        return;
    }
    if let Some(ts) = data.timestamp_ms {
        state.last_payload_ts_ms = Some(ts);
    }
    if let Some(r) = data.charge.ideal_battery_range_km {
        state.last_ideal_range_km = Some(r);
    }
    if let Some(o) = data.odometer_km {
        state.last_odometer_km = Some(o);
    }

    if state.phase == VehiclePhase::Driving
        && let Some(offline_since) = state.driving_offline_since_ms.take()
    {
        let offline_min = (now_ms.saturating_sub(offline_since.max(0) as u64)) as f64 / 60_000.0;
        let last_snap = state.last_driving_snapshot.take();
        let has_gained_range = match (&last_snap, data.charge.ideal_battery_range_km) {
            (Some(last), Some(n)) => match last.charge.ideal_battery_range_km {
                Some(l) => (n - l) > 8.04672,
                None => false,
            },
            _ => false,
        };

        if has_gained_range && offline_min >= 5.0 {
            if let Some(did) = state.active_drive_id.take() {
                effects.push(Effect::FlushPositions);
                effects.push(Effect::CloseDrive { drive_id: did });
            }
            if let Some(start_snapshot) = last_snap {
                effects.push(Effect::RecordOfflineCharge {
                    start_snapshot,
                    end_snapshot: Box::new(data.clone()),
                });
            }
            state.phase = VehiclePhase::Start;
            state.driving_offline_polls = 0;
            state.last_used_ms = now_ms;
            state.state_started_ms = now_ms;
            handle_vehicle_data(state, data, now_ms, settings, effects);
            return;
        } else if !has_gained_range && offline_min >= DRIVE_TIMEOUT_MIN as f64 {
            if let Some(did) = state.active_drive_id.take() {
                effects.push(Effect::FlushPositions);
                effects.push(Effect::CloseDrive { drive_id: did });
            }
            state.phase = VehiclePhase::Start;
            state.driving_offline_polls = 0;
            state.last_used_ms = now_ms;
            state.state_started_ms = now_ms;
            handle_vehicle_data(state, data, now_ms, settings, effects);
            return;
        } else {
            state.driving_offline_polls = 0;
            state.last_used_ms = now_ms;
            if settings.use_streaming_api && !state.stream_connected {
                state.stream_connected = true;
                effects.push(Effect::ConnectStream);
            }
        }
    }

    handle_vehicle_data(state, data, now_ms, settings, effects);
}

fn handle_asleep_or_offline(
    state: &mut VehicleState,
    target: VehiclePhase,
    db_kind: DbStateKind,
    now_ms: MonoMs,
    effects: &mut Effects,
) {
    state.pre_online_check = PreOnlineCheck::Idle;
    if state.stream_connected {
        state.stream_connected = false;
        effects.push(Effect::DisconnectStream);
    }

    match state.phase {
        VehiclePhase::Driving => {
            if target == VehiclePhase::Offline {
                if state.driving_offline_polls < 15 {
                    state.driving_offline_polls += 1;
                    state.last_used_ms = now_ms;
                    if state.driving_offline_since_ms.is_none() {
                        state.driving_offline_since_ms = state.last_payload_ts_ms;
                    }
                    effects.push(Effect::ScheduleFetch { after_ms: 5_000 });
                    return;
                }
                let elapsed_min = state
                    .driving_offline_since_ms
                    .zip(state.last_payload_ts_ms)
                    .map(|(since, now)| (now - since) / 60_000)
                    .unwrap_or(0);
                if elapsed_min < DRIVE_TIMEOUT_MIN {
                    effects.push(Effect::ScheduleFetch { after_ms: 30_000 });
                    return;
                }
            }
            if let Some(did) = state.active_drive_id.take() {
                effects.push(Effect::FlushPositions);
                effects.push(Effect::CloseDrive { drive_id: did });
            }
            transition_to_sleep(state, target, db_kind, now_ms, effects);
        }
        VehiclePhase::Charging => {
            if target == VehiclePhase::Offline {
                // Vehicle went offline briefly while charging: stay in Charging & recheck
                effects.push(Effect::ScheduleFetch { after_ms: 10_000 });
                return;
            }
            if let Some(cid) = state.active_charging_id.take() {
                effects.push(Effect::CompleteCharging { charging_id: cid });
            }
            transition_to_sleep(state, target, db_kind, now_ms, effects);
        }
        VehiclePhase::Updating => {
            effects.push(Effect::ScheduleFetch { after_ms: 10_000 });
        }
        p if p == target => {
            let next_interval = (state.asleep_interval_sec * 2).min(ASLEEP_INTERVAL_SEC);
            state.asleep_interval_sec = next_interval;
            effects.push(Effect::BroadcastSummary);
            effects.push(Effect::ScheduleFetch {
                after_ms: state.asleep_interval_sec * 1000,
            });
        }
        _ => {
            transition_to_sleep(state, target, db_kind, now_ms, effects);
        }
    }
}

fn transition_to_sleep(
    state: &mut VehicleState,
    target: VehiclePhase,
    db_kind: DbStateKind,
    now_ms: MonoMs,
    effects: &mut Effects,
) {
    state.phase = target;
    state.state_started_ms = now_ms;
    state.asleep_interval_sec = ASLEEP_INTERVAL_SEC;
    state.driving_offline_polls = 0;
    state.driving_offline_since_ms = None;
    state.last_driving_snapshot = None;
    effects.push(Effect::FlushPositions);
    effects.push(Effect::RecordDbState {
        status: db_kind,
        ts_ms: state.last_payload_ts_ms,
    });
    effects.push(Effect::BroadcastSummary);
    effects.push(Effect::ScheduleFetch {
        after_ms: ASLEEP_INTERVAL_SEC * 1000,
    });
}

fn handle_vehicle_data(
    state: &mut VehicleState,
    data: &VehicleDataSnapshot,
    now_ms: MonoMs,
    settings: &CarSettings,
    effects: &mut Effects,
) {
    state.pre_online_check = PreOnlineCheck::Idle;
    let ts_ms = data.timestamp_ms;

    // Transition from Start/Asleep/Offline/Suspended into Online first
    if matches!(
        state.phase,
        VehiclePhase::Start | VehiclePhase::Asleep | VehiclePhase::Offline
    ) {
        state.phase = VehiclePhase::Online;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        effects.push(Effect::RecordDbState {
            status: DbStateKind::Online,
            ts_ms,
        });
        if settings.use_streaming_api && !state.stream_connected {
            state.stream_connected = true;
            effects.push(Effect::ConnectStream);
        }
    }

    match state.phase {
        VehiclePhase::Driving => {
            let in_gear = data
                .drive
                .shift_state
                .as_deref()
                .is_some_and(|s| matches!(s, "D" | "N" | "R"));
            let interval_ms = if state.stream_connected {
                DEFAULT_INTERVAL_SEC * 1000
            } else {
                DRIVING_INTERVAL_MS
            };
            if in_gear {
                state.last_used_ms = now_ms;
                state.driving_offline_polls = 0;
                state.driving_offline_since_ms = None;
                state.last_driving_snapshot = Some(Box::new(data.clone()));
                effects.push(Effect::RecordPosition {
                    drive_id: state.active_drive_id,
                });
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch {
                    after_ms: interval_ms,
                });
            } else {
                // End of drive
                effects.push(Effect::RecordPosition {
                    drive_id: state.active_drive_id,
                });
                effects.push(Effect::FlushPositions);
                if let Some(did) = state.active_drive_id.take() {
                    effects.push(Effect::CloseDrive { drive_id: did });
                }
                state.phase = VehiclePhase::Online;
                state.last_used_ms = now_ms;
                state.state_started_ms = now_ms;
                state.driving_offline_polls = 0;
                state.driving_offline_since_ms = None;
                state.last_driving_snapshot = None;
                // Re-evaluate new activity (e.g. plugged in right after parking)
                dispatch_online_activity(state, data, now_ms, settings, effects);
            }
        }
        VehiclePhase::Charging => {
            state.last_used_ms = now_ms;
            let still_charging = data
                .charge
                .charging_state
                .as_deref()
                .is_some_and(|s| matches!(s, "Starting" | "Charging"));
            if let Some(cid) = state.active_charging_id {
                effects.push(Effect::RecordCharge { charging_id: cid });
            }
            if still_charging {
                let interval = determine_charge_interval(data.charge.charger_power);
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch {
                    after_ms: interval * 1000,
                });
            } else {
                if let Some(cid) = state.active_charging_id.take() {
                    effects.push(Effect::CompleteCharging { charging_id: cid });
                }
                state.phase = VehiclePhase::Online;
                state.state_started_ms = now_ms;
                dispatch_online_activity(state, data, now_ms, settings, effects);
            }
        }
        VehiclePhase::Updating => {
            state.last_used_ms = now_ms;
            match data.update_status.as_deref() {
                Some("installing") => {
                    effects.push(Effect::BroadcastSummary);
                    effects.push(Effect::ScheduleFetch {
                        after_ms: DEFAULT_INTERVAL_SEC * 1000,
                    });
                }
                Some("available") => {
                    if let Some(uid) = state.active_update_id.take() {
                        effects.push(Effect::CancelUpdate { update_id: uid });
                    }
                    state.phase = VehiclePhase::Online;
                    dispatch_online_activity(state, data, now_ms, settings, effects);
                }
                _ => {
                    if let Some(uid) = state.active_update_id.take() {
                        effects.push(Effect::FinishUpdate {
                            update_id: uid,
                            version: data.car_version.clone(),
                            ts_ms,
                        });
                    }
                    state.phase = VehiclePhase::Online;
                    dispatch_online_activity(state, data, now_ms, settings, effects);
                }
            }
        }
        VehiclePhase::Online | VehiclePhase::Suspended => {
            dispatch_online_activity(state, data, now_ms, settings, effects);
        }
        VehiclePhase::Start | VehiclePhase::Asleep | VehiclePhase::Offline => {}
    }
}

fn dispatch_online_activity(
    state: &mut VehicleState,
    data: &VehicleDataSnapshot,
    now_ms: MonoMs,
    settings: &CarSettings,
    effects: &mut Effects,
) {
    let ts_ms = data.timestamp_ms;

    if data.update_status.as_deref() == Some("installing") {
        state.phase = VehiclePhase::Updating;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        if state.stream_connected {
            state.stream_connected = false;
            effects.push(Effect::DisconnectStream);
        }
        effects.push(Effect::StartUpdate { ts_ms });
        effects.push(Effect::BroadcastSummary);
        effects.push(Effect::ScheduleFetch { after_ms: 15_000 });
        return;
    }

    if data
        .drive
        .shift_state
        .as_deref()
        .is_some_and(|s| matches!(s, "D" | "N" | "R"))
    {
        state.phase = VehiclePhase::Driving;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        state.last_driving_snapshot = Some(Box::new(data.clone()));
        effects.push(Effect::StartDrive { ts_ms });
        effects.push(Effect::BroadcastSummary);
        let interval_ms = if state.stream_connected {
            DEFAULT_INTERVAL_SEC * 1000
        } else {
            DRIVING_INTERVAL_MS
        };
        effects.push(Effect::ScheduleFetch {
            after_ms: interval_ms,
        });
        return;
    }

    if data
        .charge
        .charging_state
        .as_deref()
        .is_some_and(|s| matches!(s, "Starting" | "Charging"))
    {
        state.phase = VehiclePhase::Charging;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        if state.stream_connected {
            state.stream_connected = false;
            effects.push(Effect::DisconnectStream);
        }
        effects.push(Effect::StartCharging { ts_ms });
        effects.push(Effect::BroadcastSummary);
        effects.push(Effect::ScheduleFetch { after_ms: 5_000 });
        return;
    }

    try_to_suspend(state, data, now_ms, settings, effects);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SleepBlocker {
    UserPresent,
    Preconditioning,
    DogMode,
    SentryMode,
    DownloadingUpdate,
    DoorsOpen,
    TrunkOpen,
    Unlocked,
    PowerUsage,
}

fn can_fall_asleep(data: &VehicleDataSnapshot, settings: &CarSettings) -> Result<(), SleepBlocker> {
    if data.is_user_present == Some(true) {
        return Err(SleepBlocker::UserPresent);
    }
    if data.is_preconditioning == Some(true) {
        return Err(SleepBlocker::Preconditioning);
    }
    if data.climate_keeper_mode.as_deref() == Some("dog") {
        return Err(SleepBlocker::DogMode);
    }
    if data.sentry_mode == Some(true) {
        return Err(SleepBlocker::SentryMode);
    }
    if data.update_status.as_deref() == Some("downloading")
        && data.download_perc.unwrap_or(0) < 100
    {
        return Err(SleepBlocker::DownloadingUpdate);
    }
    if data.doors_open {
        return Err(SleepBlocker::DoorsOpen);
    }
    if data.trunk_open || data.frunk_open {
        return Err(SleepBlocker::TrunkOpen);
    }
    if settings.req_not_unlocked && data.locked == Some(false) {
        return Err(SleepBlocker::Unlocked);
    }
    if data.drive.power_kw.is_some_and(|p| p > 0) {
        return Err(SleepBlocker::PowerUsage);
    }
    Ok(())
}

fn try_to_suspend(
    state: &mut VehicleState,
    data: &VehicleDataSnapshot,
    now_ms: MonoMs,
    settings: &CarSettings,
    effects: &mut Effects,
) {
    let streaming_active = settings.use_streaming_api && state.stream_connected;
    let (idle_min, suspend_min, multiplier) = if streaming_active {
        (STREAMING_IDLE_MIN, STREAMING_SUSPEND_MIN, 2u64)
    } else {
        (
            settings.suspend_after_idle_min.max(1) as i64,
            settings.suspend_min.max(1) as i64,
            1u64,
        )
    };

    let idle_elapsed_ms = now_ms.saturating_sub(state.last_used_ms);
    let should_suspend = idle_elapsed_ms >= (idle_min as u64) * 60_000;

    match can_fall_asleep(data, settings) {
        Err(SleepBlocker::SentryMode | SleepBlocker::Preconditioning | SleepBlocker::DogMode) => {
            state.last_used_ms = now_ms;
            state.phase = VehiclePhase::Online;
            effects.push(Effect::BroadcastSummary);
            effects.push(Effect::ScheduleFetch {
                after_ms: 30 * multiplier * 1000,
            });
        }
        Err(SleepBlocker::UserPresent) => {
            state.last_used_ms = now_ms;
            state.phase = VehiclePhase::Online;
            effects.push(Effect::BroadcastSummary);
            effects.push(Effect::ScheduleFetch {
                after_ms: DEFAULT_INTERVAL_SEC * 1000,
            });
        }
        Err(
            SleepBlocker::DownloadingUpdate
            | SleepBlocker::DoorsOpen
            | SleepBlocker::TrunkOpen
            | SleepBlocker::PowerUsage,
        ) => {
            state.last_used_ms = now_ms;
            state.phase = VehiclePhase::Online;
            effects.push(Effect::BroadcastSummary);
            effects.push(Effect::ScheduleFetch {
                after_ms: DEFAULT_INTERVAL_SEC * multiplier * 1000,
            });
        }
        Err(SleepBlocker::Unlocked) => {
            // Do not reset last_used_ms so once locked the vehicle suspends immediately.
            state.phase = VehiclePhase::Online;
            effects.push(Effect::BroadcastSummary);
            effects.push(Effect::ScheduleFetch {
                after_ms: DEFAULT_INTERVAL_SEC * multiplier * 1000,
            });
        }
        Ok(()) => {
            if should_suspend {
                if state.phase != VehiclePhase::Suspended {
                    state.phase = VehiclePhase::Suspended;
                    state.state_started_ms = now_ms;
                }
                effects.push(Effect::RecordPosition { drive_id: None });
                effects.push(Effect::FlushPositions);
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch {
                    after_ms: (suspend_min as u64) * 60_000,
                });
            } else {
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch {
                    after_ms: DEFAULT_INTERVAL_SEC * multiplier * 1000,
                });
            }
        }
    }
}

fn determine_charge_interval(power_kw: Option<i16>) -> u64 {
    match power_kw {
        Some(p) if p > 0 => (250 / (p as u64)).clamp(CHARGING_INTERVAL_SEC, 20),
        _ => CHARGING_INTERVAL_SEC,
    }
}
