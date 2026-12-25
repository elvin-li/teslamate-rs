use crate::types::{
    ASLEEP_INTERVAL_SEC, CHARGING_INTERVAL_SEC, CarSettings, DEFAULT_INTERVAL_SEC, DRIVE_TIMEOUT_MIN, OFFLINE_ACTIVITY_TIMEOUT_MIN,
    DRIVING_INTERVAL_MS, DbStateKind, Effect, Effects, InputEvent, MonoMs, ONLINE_INTERVAL_SEC,
    PreOnlineCheck, STREAMING_IDLE_MIN, STREAMING_SUSPEND_MIN, StreamBlindReason, VehicleDataSnapshot, VehiclePhase,
    VehicleState, sanitize_odometer_km,
};

fn emit_api_or_defer(
    state: &VehicleState,
    now_ms: MonoMs,
    effect: Effect,
    effects: &mut Effects,
) {
    if let Some(until) = state.retry_after_until_ms
        && now_ms < until
    {
        effects.push(Effect::ScheduleFetch {
            after_ms: until - now_ms,
        });
        return;
    }
    effects.push(effect);
}

fn start_stream(state: &mut VehicleState, now_ms: MonoMs, effects: &mut Effects) {
    state.stream_active = true;
    if state.stream_heard_at_ms.is_none() {
        state.stream_heard_at_ms = Some(now_ms);
    }
    effects.push(Effect::ConnectStream);
}

fn disconnect_stream(state: &mut VehicleState, effects: &mut Effects) {
    state.stream_active = false;
    state.stream_connected = false;
    state.stream_blind = None;
    state.stream_heard_at_ms = None;
    effects.push(Effect::DisconnectStream);
}

fn mark_stream_blind(state: &mut VehicleState, reason: StreamBlindReason) {
    if !state.stream_active && !state.stream_connected {
        return;
    }
    if reason == StreamBlindReason::Connection
        && matches!(
            state.stream_blind,
            Some(
                StreamBlindReason::Garbled
                    | StreamBlindReason::TooManyDisconnects
                    | StreamBlindReason::TokensExpired
                    | StreamBlindReason::Silent
            )
        )
    {
        return;
    }
    state.stream_blind = Some(reason);
}

fn notice_silence(state: &mut VehicleState, now_ms: MonoMs, settings: &CarSettings) {
    if (state.stream_active || state.stream_connected)
        && state.stream_blind.is_none()
        && let Some(heard_at) = state.stream_heard_at_ms
    {
        let suspend_ms = (settings.suspend_min.max(1) as u64) * 60_000;
        if now_ms.saturating_sub(heard_at) >= suspend_ms {
            state.stream_blind = Some(StreamBlindReason::Silent);
        }
    }
}

fn heard_from_stream(state: &mut VehicleState, now_ms: MonoMs) {
    if state.stream_active || state.stream_connected {
        state.stream_blind = None;
        state.stream_heard_at_ms = Some(now_ms);
    }
}

fn close_pending_activities(state: &mut VehicleState, effects: &mut Effects) {
    if let Some(did) = state.active_drive_id.take() {
        effects.push(Effect::FlushPositions);
        effects.push(Effect::CloseDrive { drive_id: did });
    }
    state.driving_shift_none_polls = 0;
    state.newest_drive_pos_ts_ms = None;
    if let Some(cid) = state.active_charging_id.take() {
        effects.push(Effect::CompleteCharging { charging_id: cid });
    }
}

/// Pure, deterministic, zero-I/O vehicle telemetry state machine.
///
/// Anti-vampire invariant: `Effect::FetchVehicleData` is never emitted on `FetchTick`
/// while in `Start`, `Suspended`, `Asleep`, or `Offline` (only non-waking `PollVehicleSummary`).
pub fn transition(
    mut state: VehicleState,
    event: InputEvent,
    now_ms: MonoMs,
    settings: &CarSettings,
) -> (VehicleState, Effects) {
    let mut effects = Effects::new();

    match event {
        InputEvent::FetchTick => {
            notice_silence(&mut state, now_ms, settings);
            if let Some(until) = state.retry_after_until_ms {
                if now_ms < until {
                    effects.push(Effect::ScheduleFetch {
                        after_ms: until - now_ms,
                    });
                    return (state, effects);
                }
                state.retry_after_until_ms = None;
            }
            match state.phase {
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
                    effects.push(Effect::PollVehicleSummary);
                }
            }
        }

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
                let suspend_sec = if settings.use_streaming_api && state.is_stream_reliable() {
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
                emit_api_or_defer(&state, now_ms, Effect::PollVehicleSummary, &mut effects);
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

        InputEvent::StreamConnected => {
            state.stream_active = true;
            state.stream_connected = true;
            if state.stream_heard_at_ms.is_none() {
                state.stream_heard_at_ms = Some(now_ms);
            }
            if state.stream_blind == Some(StreamBlindReason::Connection) {
                state.stream_blind = None;
            }
            notice_silence(&mut state, now_ms, settings);
            effects.push(Effect::BroadcastSummary);
        }

        InputEvent::StreamBlind(reason) => {
            mark_stream_blind(&mut state, reason);
        }

        InputEvent::StreamStopped => {
            state.stream_active = false;
            state.stream_connected = false;
            state.stream_blind = None;
            state.stream_heard_at_ms = None;
            if matches!(state.phase, VehiclePhase::Asleep | VehiclePhase::Offline) {
                state.pre_online_check = PreOnlineCheck::Idle;
            }
            effects.push(Effect::BroadcastSummary);
        }

        InputEvent::StreamVehicleOffline => {
            emit_api_or_defer(&state, now_ms, Effect::PollVehicleSummary, &mut effects);
        }

        InputEvent::StreamInactive => {
            match state.phase {
                VehiclePhase::Asleep | VehiclePhase::Offline => {
                    state.pre_online_check = PreOnlineCheck::Idle;
                }
                VehiclePhase::Suspended => {
                    emit_api_or_defer(&state, now_ms, Effect::PollVehicleSummary, &mut effects);
                }
                _ => {}
            }
        }

        InputEvent::StreamFrame(frame) => {
            if state
                .last_stream_ts_ms
                .is_some_and(|ts| frame.timestamp_ms < ts)
            {
                return (state, effects);
            }
            if matches!(state.phase, VehiclePhase::Online | VehiclePhase::Suspended)
                && state
                    .last_poll_ts_ms
                    .is_some_and(|ts| frame.timestamp_ms < ts)
            {
                return (state, effects);
            }
            heard_from_stream(&mut state, now_ms);
            state.last_stream_ts_ms = Some(frame.timestamp_ms);

            match state.phase {
                VehiclePhase::Asleep | VehiclePhase::Offline => {
                    if matches!(
                        state.pre_online_check,
                        PreOnlineCheck::Probing | PreOnlineCheck::ConfirmedFake
                    ) {
                        if frame.power_kw.is_some() {
                            state.pre_online_check = PreOnlineCheck::ConfirmedReal;
                            emit_api_or_defer(&state, now_ms, Effect::FetchVehicleData, &mut effects);
                        } else {
                            state.pre_online_check = PreOnlineCheck::ConfirmedFake;
                        }
                    }
                }
                VehiclePhase::Driving => {
                    state.last_used_ms = now_ms;
                    state.driving_offline_polls = 0;
                    state.driving_offline_since_ms = None;
                    if let Some(o) = sanitize_odometer_km(state.last_odometer_km, frame.odometer_km) {
                        state.last_odometer_km = Some(o);
                    }
                    let still_driving = frame
                        .shift_state
                        .as_deref()
                        .is_some_and(|s| matches!(s, "D" | "N" | "R"))
                        || (frame.shift_state.is_none()
                            && frame.speed_kmh.is_some_and(|s| s > 0));
                    if still_driving {
                        state.driving_shift_none_polls = 0;
                        state.newest_drive_pos_ts_ms = Some(
                            state
                                .newest_drive_pos_ts_ms
                                .map_or(frame.timestamp_ms, |prev| prev.max(frame.timestamp_ms)),
                        );
                        if frame.latitude.is_some() && frame.longitude.is_some() {
                            effects.push(Effect::RecordStreamPosition {
                                drive_id: state.active_drive_id,
                                frame: Box::new(frame),
                            });
                        }
                    } else {
                        effects.push(Effect::ScheduleFetch { after_ms: 1_000 });
                        emit_api_or_defer(&state, now_ms, Effect::FetchVehicleData, &mut effects);
                    }
                    effects.push(Effect::BroadcastSummary);
                }
                VehiclePhase::Online => {
                    if state
                        .last_poll_ts_ms
                        .is_some_and(|ts| frame.timestamp_ms < ts)
                    {
                        return (state, effects);
                    }
                    let driving = frame
                        .shift_state
                        .as_deref()
                        .is_some_and(|s| matches!(s, "D" | "N" | "R"));
                    let charging = frame.shift_state.is_none()
                        && frame.power_kw.is_some_and(|p| p < 0)
                        && !state.suppress_stream_charge_detect;
                    if driving {
                        start_drive_from_stream(&mut state, frame, now_ms, &mut effects);
                    } else if charging {
                        emit_api_or_defer(&state, now_ms, Effect::FetchVehicleData, &mut effects);
                        effects.push(Effect::BroadcastSummary);
                    } else {
                        if frame.power_kw == Some(0) {
                            state.suppress_stream_charge_detect = false;
                        }
                        effects.push(Effect::BroadcastSummary);
                    }
                }
                VehiclePhase::Suspended => {
                    if state
                        .last_poll_ts_ms
                        .is_some_and(|ts| frame.timestamp_ms < ts)
                    {
                        return (state, effects);
                    }
                    let driving = frame
                        .shift_state
                        .as_deref()
                        .is_some_and(|s| matches!(s, "D" | "N" | "R"));
                    let charging_power = frame.shift_state.is_none()
                        && frame.power_kw.is_some_and(|p| p < 0)
                        && !state.suppress_stream_charge_detect;
                    let usage_power = matches!(frame.shift_state.as_deref(), None | Some("P"))
                        && frame.power_kw.is_some_and(|p| p >= 2);
                    if frame.power_kw == Some(0) {
                        state.suppress_stream_charge_detect = false;
                    }
                    if driving {
                        start_drive_from_stream(&mut state, frame, now_ms, &mut effects);
                    } else {
                        if charging_power || usage_power {
                            state.phase = VehiclePhase::Online;
                            state.last_used_ms = now_ms;
                            state.state_started_ms = now_ms;
                            emit_api_or_defer(&state, now_ms, Effect::FetchVehicleData, &mut effects);
                        }
                        effects.push(Effect::BroadcastSummary);
                    }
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
                if matches!(
                    state.phase,
                    VehiclePhase::Driving
                        | VehiclePhase::Charging
                        | VehiclePhase::Updating
                        | VehiclePhase::Online
                        | VehiclePhase::Suspended
                ) {
                    close_pending_activities(&mut state, &mut effects);
                    if let Some(uid) = state.active_update_id.take() {
                        effects.push(Effect::CancelUpdate { update_id: uid });
                    }
                    disconnect_stream(&mut state, &mut effects);
                    state.phase = VehiclePhase::Start;
                    state.pre_online_check = PreOnlineCheck::Idle;
                    state.driving_offline_polls = 0;
                    state.driving_shift_none_polls = 0;
                    state.driving_offline_since_ms = None;
                    state.activity_offline_since_ms = None;
                    state.last_driving_snapshot = None;
                    effects.push(Effect::BroadcastSummary);
                } else if state.stream_active || state.stream_connected {
                    disconnect_stream(&mut state, &mut effects);
                }
                effects.push(Effect::ScheduleFetch {
                    after_ms: ONLINE_INTERVAL_SEC * 1000,
                });
                return (state, effects);
            }
            if let Some(sec) = retry_after_sec {
                state.retry_after_until_ms = Some(now_ms.saturating_add(sec.saturating_mul(1000)));
                effects.push(Effect::ScheduleFetch {
                    after_ms: sec.saturating_mul(1000),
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
            state.retry_after_until_ms = None;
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
                                    start_stream(&mut state, now_ms, &mut effects);
                                    effects.push(Effect::ScheduleFetch {
                                        after_ms: ASLEEP_INTERVAL_SEC * 1000,
                                    });
                                }
                                PreOnlineCheck::Probing => {
                                    // `stream_connected` fires on `control:hello` before any vehicle telemetry.
                                    // Keep waiting for a real `StreamFrame` with `power_kw.is_some()`, unless
                                    // streaming has gone blind — in which case fall back to FetchVehicleData so
                                    // real online/charging sessions never get trapped in Offline forever.
                                    if state.stream_blind.is_some() {
                                        emit_api_or_defer(
                                            &state,
                                            now_ms,
                                            Effect::FetchVehicleData,
                                            &mut effects,
                                        );
                                    } else {
                                        if !state.stream_connected {
                                            start_stream(&mut state, now_ms, &mut effects);
                                        }
                                        effects.push(Effect::ScheduleFetch {
                                            after_ms: ASLEEP_INTERVAL_SEC * 1000,
                                        });
                                    }
                                }
                                PreOnlineCheck::ConfirmedFake => {
                                    effects.push(Effect::ScheduleFetch {
                                        after_ms: ASLEEP_INTERVAL_SEC * 1000,
                                    });
                                }
                                PreOnlineCheck::ConfirmedReal => {
                                    emit_api_or_defer(
                                        &state,
                                        now_ms,
                                        Effect::FetchVehicleData,
                                        &mut effects,
                                    );
                                }
                            }
                        } else {
                            emit_api_or_defer(
                                &state,
                                now_ms,
                                Effect::FetchVehicleData,
                                &mut effects,
                            );
                        }
                    }
                    VehiclePhase::Suspended => {
                        if settings.use_streaming_api && state.is_stream_reliable() {
                            let suspend_sec = STREAMING_SUSPEND_MIN as u64 * 60;
                            effects.push(Effect::ScheduleFetch {
                                after_ms: suspend_sec * 1000,
                            });
                        } else {
                            // Upstream #6106: while the stream cannot be relied upon (blind or not running),
                            // poll as without streaming once the car is confirmed online so drives are never missed.
                            if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
                                start_stream(&mut state, now_ms, &mut effects);
                            }
                            emit_api_or_defer(
                                &state,
                                now_ms,
                                Effect::FetchVehicleData,
                                &mut effects,
                            );
                        }
                    }
                    VehiclePhase::Start => {
                        if settings.use_streaming_api
                            && state.active_drive_id.is_none()
                            && state.active_charging_id.is_none()
                        {
                            state.phase = VehiclePhase::Offline;
                            state.pre_online_check = PreOnlineCheck::Probing;
                            start_stream(&mut state, now_ms, &mut effects);
                            effects.push(Effect::BroadcastSummary);
                            effects.push(Effect::ScheduleFetch {
                                after_ms: ASLEEP_INTERVAL_SEC * 1000,
                            });
                        } else {
                            emit_api_or_defer(
                                &state,
                                now_ms,
                                Effect::FetchVehicleData,
                                &mut effects,
                            );
                        }
                    }
                    VehiclePhase::Online
                    | VehiclePhase::Driving
                    | VehiclePhase::Charging
                    | VehiclePhase::Updating => {
                        let wait_sec = if settings.use_streaming_api {
                            ASLEEP_INTERVAL_SEC
                        } else {
                            10
                        };
                        effects.push(Effect::ScheduleFetch {
                            after_ms: wait_sec * 1000,
                        });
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

        InputEvent::IncompleteVehicleData => {
            if matches!(state.phase, VehiclePhase::Asleep | VehiclePhase::Offline) {
                state.pre_online_check = PreOnlineCheck::Idle;
                disconnect_stream(&mut state, &mut effects);
            }
            let wait_sec = if settings.use_streaming_api {
                ASLEEP_INTERVAL_SEC
            } else {
                10
            };
            effects.push(Effect::ScheduleFetch {
                after_ms: wait_sec * 1000,
            });
        }
    }

    (state, effects)
}

fn start_drive_from_stream(
    state: &mut VehicleState,
    frame: crate::types::StreamSnapshot,
    now_ms: MonoMs,
    effects: &mut Effects,
) {
    let ts_ms = Some(frame.timestamp_ms);
    state.phase = VehiclePhase::Driving;
    state.last_used_ms = now_ms;
    state.state_started_ms = now_ms;
    state.driving_shift_none_polls = 0;
    state.suppress_stream_charge_detect = false;
    state.newest_drive_pos_ts_ms = ts_ms;
    if let Some(o) = sanitize_odometer_km(state.last_odometer_km, frame.odometer_km) {
        state.last_odometer_km = Some(o);
    }
    if let Some(did) = state.active_drive_id {
        if frame.latitude.is_some() && frame.longitude.is_some() {
            effects.push(Effect::RecordStreamPosition {
                drive_id: Some(did),
                frame: Box::new(frame),
            });
        }
    } else {
        effects.push(Effect::StartDrive {
            ts_ms,
            initial_frame: Some(Box::new(frame)),
        });
    }
    effects.push(Effect::BroadcastSummary);
    effects.push(Effect::ScheduleFetch {
        after_ms: DEFAULT_INTERVAL_SEC * 1000,
    });
    emit_api_or_defer(state, now_ms, Effect::FetchVehicleData, effects);
}

fn handle_driving_offline(state: &mut VehicleState, now_ms: MonoMs, effects: &mut Effects) {
    state.pre_online_check = PreOnlineCheck::Idle;
    disconnect_stream(state, effects);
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
        }
        state.newest_drive_pos_ts_ms = None;
        transition_to_sleep(state, VehiclePhase::Offline, DbStateKind::Offline, now_ms, effects);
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
    state.retry_after_until_ms = None;
    state.activity_offline_since_ms = None;
    if let (Some(ts), Some(last_ts)) = (data.drive.timestamp_ms, state.last_poll_ts_ms)
        && ts < last_ts
    {
        effects.push(Effect::ScheduleFetch { after_ms: 5_000 });
        return;
    }
    if let Some(ts) = data.drive.timestamp_ms {
        state.last_poll_ts_ms = Some(ts);
    }
    if let Some(ts) = data.timestamp_ms.or(data.drive.timestamp_ms) {
        state.last_payload_ts_ms = Some(state.last_payload_ts_ms.map_or(ts, |prev| prev.max(ts)));
    }
    if let Some(r) = data.charge.ideal_battery_range_km {
        state.last_ideal_range_km = Some(r);
    }
    if let Some(o) = sanitize_odometer_km(state.last_odometer_km, data.odometer_km) {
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
            if let Some(mut start_snapshot) = last_snap {
                if let Some(min_ts) = state.last_stream_ts_ms {
                    let clamped_ts = start_snapshot.timestamp_ms.map_or(min_ts, |t| t.max(min_ts));
                    start_snapshot.timestamp_ms = Some(clamped_ts);
                    start_snapshot.charge.timestamp_ms = Some(
                        start_snapshot
                            .charge
                            .timestamp_ms
                            .map_or(min_ts, |t| t.max(min_ts)),
                    );
                }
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
            if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
                start_stream(state, now_ms, effects);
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
    disconnect_stream(state, effects);

    match state.phase {
        VehiclePhase::Driving => {
            if target == VehiclePhase::Offline {
                handle_driving_offline(state, now_ms, effects);
                return;
            }
            close_pending_activities(state, effects);
            if let Some(uid) = state.active_update_id.take() {
                effects.push(Effect::CancelUpdate { update_id: uid });
            }
            transition_to_sleep(state, target, db_kind, now_ms, effects);
        }
        VehiclePhase::Charging | VehiclePhase::Updating => {
            if target == VehiclePhase::Offline {
                let since = *state.activity_offline_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) < OFFLINE_ACTIVITY_TIMEOUT_MIN * 60_000 {
                    // Vehicle went offline briefly while charging/updating: stay & recheck
                    effects.push(Effect::ScheduleFetch { after_ms: 10_000 });
                    return;
                }
            }
            close_pending_activities(state, effects);
            if let Some(uid) = state.active_update_id.take() {
                effects.push(Effect::CancelUpdate { update_id: uid });
            }
            transition_to_sleep(state, target, db_kind, now_ms, effects);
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
            close_pending_activities(state, effects);
            if let Some(uid) = state.active_update_id.take() {
                effects.push(Effect::CancelUpdate { update_id: uid });
            }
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
    state.driving_shift_none_polls = 0;
    state.driving_offline_since_ms = None;
    state.activity_offline_since_ms = None;
    state.last_driving_snapshot = None;
    state.last_poll_ts_ms = None;
    state.last_stream_ts_ms = None;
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
    let entered_online = matches!(
        state.phase,
        VehiclePhase::Start | VehiclePhase::Asleep | VehiclePhase::Offline
    );
    if entered_online {
        state.phase = VehiclePhase::Online;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        effects.push(Effect::RecordDbState {
            status: DbStateKind::Online,
            ts_ms,
        });
        if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
            start_stream(state, now_ms, effects);
        }
    }

    match state.phase {
        VehiclePhase::Driving => {
            let in_gear = data
                .drive
                .shift_state
                .as_deref()
                .is_some_and(|s| matches!(s, "D" | "N" | "R"));
            let interval_ms = if settings.use_streaming_api && state.is_stream_reliable() {
                DEFAULT_INTERVAL_SEC * 1000
            } else {
                DRIVING_INTERVAL_MS
            };
            if in_gear {
                state.last_used_ms = now_ms;
                state.driving_offline_polls = 0;
                state.driving_shift_none_polls = 0;
                state.driving_offline_since_ms = None;
                state.last_driving_snapshot = Some(Box::new(data.clone()));
                if let Some(ts) = ts_ms {
                    state.newest_drive_pos_ts_ms = Some(
                        state
                            .newest_drive_pos_ts_ms
                            .map_or(ts, |prev| prev.max(ts)),
                    );
                }
                effects.push(Effect::RecordPosition {
                    drive_id: state.active_drive_id,
                });
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch {
                    after_ms: interval_ms,
                });
            } else if state
                .newest_drive_pos_ts_ms
                .is_some_and(|s_ts| ts_ms.is_some_and(|p_ts| p_ts < s_ts))
            {
                // Ignore a REST poll whose timestamp strictly predates the newest stream moving frame.
                effects.push(Effect::RecordPosition {
                    drive_id: state.active_drive_id,
                });
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch { after_ms: 2_000 });
            } else if data.drive.shift_state.is_none()
                && state.driving_shift_none_polls == 0
                && !data
                    .charge
                    .charging_state
                    .as_deref()
                    .is_some_and(|s| matches!(s, "Starting" | "Charging"))
            {
                // Debounce a single transient `shift_state: null` CAN/MCU glitch during an active
                // drive before closing; explicit `Some("P")` or charging closes immediately.
                state.driving_shift_none_polls = 1;
                effects.push(Effect::BroadcastSummary);
                effects.push(Effect::ScheduleFetch { after_ms: 2_000 });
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
                state.driving_shift_none_polls = 0;
                state.driving_offline_since_ms = None;
                state.last_driving_snapshot = None;
                state.newest_drive_pos_ts_ms = None;
                // Re-evaluate new activity (e.g. plugged in right after parking)
                dispatch_online_activity(state, data, now_ms, settings, false, effects);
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
                if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
                    start_stream(state, now_ms, effects);
                }
                dispatch_online_activity(state, data, now_ms, settings, false, effects);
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
                    if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
                        start_stream(state, now_ms, effects);
                    }
                    dispatch_online_activity(state, data, now_ms, settings, false, effects);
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
                    if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
                        start_stream(state, now_ms, effects);
                    }
                    dispatch_online_activity(state, data, now_ms, settings, false, effects);
                }
            }
        }
        VehiclePhase::Online | VehiclePhase::Suspended => {
            dispatch_online_activity(state, data, now_ms, settings, entered_online, effects);
        }
        VehiclePhase::Start | VehiclePhase::Asleep | VehiclePhase::Offline => {}
    }
}

fn dispatch_online_activity(
    state: &mut VehicleState,
    data: &VehicleDataSnapshot,
    now_ms: MonoMs,
    settings: &CarSettings,
    entered_online: bool,
    effects: &mut Effects,
) {
    let ts_ms = data.timestamp_ms;

    if data.update_status.as_deref() == Some("installing") {
        close_pending_activities(state, effects);
        state.phase = VehiclePhase::Updating;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        disconnect_stream(state, effects);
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
        if let Some(cid) = state.active_charging_id.take() {
            effects.push(Effect::CompleteCharging { charging_id: cid });
        }
        state.phase = VehiclePhase::Driving;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        state.driving_shift_none_polls = 0;
        state.suppress_stream_charge_detect = false;
        state.newest_drive_pos_ts_ms = ts_ms;
        state.last_driving_snapshot = Some(Box::new(data.clone()));
        if settings.use_streaming_api && !state.stream_active && !state.stream_connected {
            start_stream(state, now_ms, effects);
        }
        if let Some(did) = state.active_drive_id {
            effects.push(Effect::RecordPosition { drive_id: Some(did) });
        } else {
            effects.push(Effect::StartDrive {
                ts_ms,
                initial_frame: None,
            });
        }
        effects.push(Effect::BroadcastSummary);
        let interval_ms = if settings.use_streaming_api && state.is_stream_reliable() {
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
        if let Some(did) = state.active_drive_id.take() {
            effects.push(Effect::FlushPositions);
            effects.push(Effect::CloseDrive { drive_id: did });
        }
        state.newest_drive_pos_ts_ms = None;
        state.phase = VehiclePhase::Charging;
        state.last_used_ms = now_ms;
        state.state_started_ms = now_ms;
        state.suppress_stream_charge_detect = false;
        disconnect_stream(state, effects);
        if let Some(cid) = state.active_charging_id {
            effects.push(Effect::RecordCharge { charging_id: cid });
        } else {
            effects.push(Effect::StartCharging { ts_ms });
        }
        effects.push(Effect::BroadcastSummary);
        effects.push(Effect::ScheduleFetch { after_ms: 5_000 });
        return;
    }

    close_pending_activities(state, effects);
    state.suppress_stream_charge_detect = data.drive.power_kw.is_some_and(|p| p < 0);

    try_to_suspend(state, data, now_ms, settings, effects);
    if entered_online && state.phase == VehiclePhase::Online {
        effects.push(Effect::RecordPosition { drive_id: None });
        effects.push(Effect::FlushPositions);
    }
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
    if matches!(data.climate_keeper_mode.as_deref(), Some("dog" | "camp" | "keep")) {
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
    let streaming_active = settings.use_streaming_api && state.is_stream_reliable();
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

#[cfg(test)]
mod proptests {
    use super::*;
    use crate::types::{ChargeSnapshot, DriveSnapshot, StreamSnapshot};

    struct XorShift64(u64);
    impl XorShift64 {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn range(&mut self, upper: u64) -> u64 {
            self.next() % upper
        }
    }

    #[test]
    fn anti_wakeup_and_activity_cleanup_invariants_hold_over_10000_random_steps() {
        for streaming_enabled in [true, false] {
            let mut rng = XorShift64(0x5EED_CAFE_2026_1225 ^ (streaming_enabled as u64));
            let settings = CarSettings {
                use_streaming_api: streaming_enabled,
                req_not_unlocked: true,
                ..CarSettings::default()
            };
            let mut now_ms: MonoMs = 1_000_000;
            let mut state = VehicleState::new(now_ms);
            let mut next_id: i32 = 1;

            for step in 0..10_000 {
                now_ms += rng.range(120_000);
                let prev_phase = state.phase;
                let prev_retry_until = state.retry_after_until_ms;

                let ev = match rng.range(16) {
                    0..=3 => InputEvent::FetchTick,
                    4 => InputEvent::StorePositionTick,
                    5..=6 => {
                        let api_state = match rng.range(3) {
                            0 => "asleep",
                            1 => "offline",
                            _ => "online",
                        };
                        InputEvent::VehicleSummary {
                            api_state: api_state.to_owned(),
                            display_name: Some("Model Y".to_owned()),
                        }
                    }
                    7..=8 => {
                        let mut snap = VehicleDataSnapshot {
                            timestamp_ms: Some(now_ms as i64),
                            odometer_km: Some(15_000.0 + (step as f64) * 0.1),
                            locked: Some(rng.range(4) != 0),
                            sentry_mode: Some(rng.range(8) == 0),
                            is_user_present: Some(rng.range(10) == 0),
                            ..VehicleDataSnapshot::default()
                        };
                        match rng.range(4) {
                            0 => {
                                snap.drive = DriveSnapshot {
                                    timestamp_ms: Some(now_ms as i64),
                                    latitude: Some(24.48),
                                    longitude: Some(118.09),
                                    speed_kmh: Some(60),
                                    power_kw: Some(25),
                                    shift_state: Some("D".to_owned()),
                                    ..DriveSnapshot::default()
                                };
                            }
                            1 => {
                                snap.charge = ChargeSnapshot {
                                    timestamp_ms: Some(now_ms as i64),
                                    charging_state: Some("Charging".to_owned()),
                                    battery_level: Some(72),
                                    ideal_battery_range_km: Some(360.0),
                                    charger_power: Some(11),
                                    ..ChargeSnapshot::default()
                                };
                            }
                            2 => {
                                snap.update_status = Some("installing".to_owned());
                                snap.car_version = Some("2026.44.25".to_owned());
                            }
                            _ => {}
                        }
                        InputEvent::VehicleData(Box::new(snap))
                    }
                    9 => InputEvent::VehicleOffline,
                    10 => InputEvent::StreamConnected,
                    11 => {
                        let reason = match rng.range(5) {
                            0 => StreamBlindReason::Connection,
                            1 => StreamBlindReason::Garbled,
                            2 => StreamBlindReason::TooManyDisconnects,
                            3 => StreamBlindReason::TokensExpired,
                            _ => StreamBlindReason::Silent,
                        };
                        InputEvent::StreamBlind(reason)
                    }
                    12 => InputEvent::StreamFrame(StreamSnapshot {
                        timestamp_ms: now_ms as i64,
                        speed_kmh: if rng.range(2) == 0 { Some(45) } else { Some(0) },
                        odometer_km: Some(15_000.0 + (step as f64) * 0.1),
                        soc: Some(70),
                        elevation_m: Some(15),
                        heading: Some(90),
                        latitude: Some(24.48),
                        longitude: Some(118.09),
                        power_kw: Some(10),
                        shift_state: if rng.range(2) == 0 {
                            Some("D".to_owned())
                        } else {
                            None
                        },
                        rated_range_km: Some(350.0),
                        est_range_km: Some(340.0),
                    }),
                    13 => InputEvent::ApiError {
                        retry_after_sec: if rng.range(2) == 0 { Some(30) } else { None },
                        in_service: rng.range(4) == 0,
                        unauthorized: rng.range(6) == 0,
                    },
                    14 => {
                        if rng.range(2) == 0 {
                            InputEvent::SuspendLogging
                        } else {
                            InputEvent::ResumeLogging
                        }
                    }
                    _ => InputEvent::StreamInactive,
                };

                let is_tick = matches!(ev, InputEvent::FetchTick | InputEvent::StorePositionTick);
                let (mut next_state, effects) = transition(state, ev, now_ms, &settings);

                // Invariant 1: Periodic ticks while Start / Suspended / Asleep / Offline MUST NEVER emit FetchVehicleData.
                if is_tick
                    && matches!(
                        prev_phase,
                        VehiclePhase::Start
                            | VehiclePhase::Suspended
                            | VehiclePhase::Asleep
                            | VehiclePhase::Offline
                    )
                {
                    assert!(
                        !effects.iter().any(|e| matches!(e, Effect::FetchVehicleData)),
                        "step {step} ({prev_phase:?}) emitted vampire wakeup FetchVehicleData!"
                    );
                }

                // Invariant 2: Active 429 Retry-After window MUST suppress API polling calls.
                if let Some(until) = prev_retry_until
                    && now_ms < until
                    && is_tick
                {
                    assert!(
                        !effects.iter().any(|e| matches!(
                            e,
                            Effect::FetchVehicleData | Effect::PollVehicleSummary
                        )),
                        "step {step} violated 429 Retry-After backoff!"
                    );
                }

                // Feed back DB ID allocations deterministically when StartDrive/StartCharging/StartUpdate emitted.
                for eff in &effects {
                    match eff {
                        Effect::StartDrive { .. } => {
                            let id = next_id;
                            next_id += 1;
                            let (s2, _) = transition(
                                next_state,
                                InputEvent::DriveStarted { drive_id: id },
                                now_ms,
                                &settings,
                            );
                            next_state = s2;
                        }
                        Effect::StartCharging { .. } => {
                            let id = next_id;
                            next_id += 1;
                            let (s2, _) = transition(
                                next_state,
                                InputEvent::ChargingStarted { charging_id: id },
                                now_ms,
                                &settings,
                            );
                            next_state = s2;
                        }
                        Effect::StartUpdate { .. } => {
                            let id = next_id;
                            next_id += 1;
                            let (s2, _) = transition(
                                next_state,
                                InputEvent::UpdateStarted { update_id: id },
                                now_ms,
                                &settings,
                            );
                            next_state = s2;
                        }
                        _ => {}
                    }
                }

                // Invariant 3: Sleeping or Suspended car must not leak active drive or charging sessions.
                if matches!(next_state.phase, VehiclePhase::Asleep | VehiclePhase::Suspended) {
                    assert!(
                        next_state.active_drive_id.is_none()
                            && next_state.active_charging_id.is_none(),
                        "step {step} entered {:?} with unclosed session!",
                        next_state.phase
                    );
                }

                state = next_state;
            }
        }
    }

    #[test]
    fn sanitize_odometer_rejects_corrupted_zero_nan_and_backward_jumps() {
        assert_eq!(sanitize_odometer_km(None, Some(0.0)), None);
        assert_eq!(sanitize_odometer_km(None, Some(-12.5)), None);
        assert_eq!(sanitize_odometer_km(None, Some(f64::NAN)), None);
        assert_eq!(sanitize_odometer_km(None, Some(6_000_000.0)), None);
        assert_eq!(sanitize_odometer_km(None, Some(18_250.4)), Some(18_250.4));
        assert_eq!(sanitize_odometer_km(Some(18_250.4), Some(18_250.1)), Some(18_250.1));
        assert_eq!(sanitize_odometer_km(Some(18_250.4), Some(18_200.0)), None);
        assert_eq!(sanitize_odometer_km(Some(18_250.4), Some(0.0)), None);
    }

    #[test]
    fn driving_debounces_single_null_shift_state_glitch_but_closes_immediately_on_park() {
        let settings = CarSettings {
            use_streaming_api: false,
            ..CarSettings::default()
        };
        let mut state = VehicleState::new(1_000);
        state.phase = VehiclePhase::Driving;
        state.active_drive_id = Some(101);
        state.last_odometer_km = Some(25_000.0);

        let glitch = VehicleDataSnapshot {
            timestamp_ms: Some(2_000),
            odometer_km: Some(0.0),
            drive: DriveSnapshot {
                timestamp_ms: Some(2_000),
                shift_state: None,
                speed_kmh: Some(0),
                ..DriveSnapshot::default()
            },
            ..VehicleDataSnapshot::default()
        };
        let (s1, eff1) = transition(state, InputEvent::VehicleData(Box::new(glitch.clone())), 2_000, &settings);
        assert_eq!(s1.phase, VehiclePhase::Driving);
        assert_eq!(s1.active_drive_id, Some(101));
        assert_eq!(s1.driving_shift_none_polls, 1);
        assert_eq!(s1.last_odometer_km, Some(25_000.0));
        assert!(!eff1.iter().any(|e| matches!(e, Effect::CloseDrive { .. })));
        assert!(eff1.contains(&Effect::ScheduleFetch { after_ms: 2_000 }));

        let back_in_d = VehicleDataSnapshot {
            timestamp_ms: Some(4_000),
            odometer_km: Some(25_000.2),
            drive: DriveSnapshot {
                timestamp_ms: Some(4_000),
                shift_state: Some("D".to_owned()),
                speed_kmh: Some(30),
                ..DriveSnapshot::default()
            },
            ..VehicleDataSnapshot::default()
        };
        let (s2, _) = transition(s1.clone(), InputEvent::VehicleData(Box::new(back_in_d)), 4_000, &settings);
        assert_eq!(s2.phase, VehiclePhase::Driving);
        assert_eq!(s2.driving_shift_none_polls, 0);
        assert_eq!(s2.last_odometer_km, Some(25_000.2));

        let mut glitch2 = glitch;
        glitch2.timestamp_ms = Some(4_000);
        glitch2.drive.timestamp_ms = Some(4_000);
        let (s_closed, eff_closed) = transition(s1, InputEvent::VehicleData(Box::new(glitch2)), 4_000, &settings);
        assert_eq!(s_closed.phase, VehiclePhase::Online);
        assert!(eff_closed.contains(&Effect::CloseDrive { drive_id: 101 }));

        let parked = VehicleDataSnapshot {
            timestamp_ms: Some(6_000),
            drive: DriveSnapshot {
                timestamp_ms: Some(6_000),
                shift_state: Some("P".to_owned()),
                ..DriveSnapshot::default()
            },
            ..VehicleDataSnapshot::default()
        };
        let (s_p, eff_p) = transition(s2, InputEvent::VehicleData(Box::new(parked)), 6_000, &settings);
        assert_eq!(s_p.phase, VehiclePhase::Online);
        assert!(eff_p.contains(&Effect::CloseDrive { drive_id: 101 }));
    }

    #[test]
    fn camp_and_keep_climate_keeper_modes_prevent_premature_suspend() {
        use crate::types::DriveSnapshot;
        let settings = CarSettings::default();
        for mode in ["dog", "camp", "keep"] {
            let mut state = VehicleState::new(0);
            state.phase = VehiclePhase::Online;
            state.last_used_ms = 0;
            let snap = VehicleDataSnapshot {
                timestamp_ms: Some(30 * 60_000),
                climate_keeper_mode: Some(mode.to_owned()),
                locked: Some(true),
                drive: DriveSnapshot::default(),
                ..VehicleDataSnapshot::default()
            };
            let (next, _) = transition(
                state,
                InputEvent::VehicleData(Box::new(snap)),
                30 * 60_000,
                &settings,
            );
            assert_eq!(
                next.phase,
                VehiclePhase::Online,
                "climate_keeper_mode={mode} must keep vehicle Online instead of Suspending"
            );
        }
    }
}
