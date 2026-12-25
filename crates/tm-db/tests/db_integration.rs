use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use sqlx::PgPool;
use tm_db::analytics::{
    DrivesFilter, fetch_drive_gpx_page, get_battery_health, get_charge_telemetry,
    get_drive_gpx_meta, get_drive_telemetry, get_efficiency_by_temp, list_drives,
    update_charge_cost,
};
use tm_db::queries::{
    CarUpsert, GeofenceInput, complete_charging_process, create_geofence, insert_charge,
    start_charging_process, start_drive, start_state, upsert_car,
};
use tm_db::types::{BillingType, LengthUnit, NewCharge, PreferredRange, StateStatus, TemperatureUnit};
use tm_db::{CloseDriveOutcome, DbConfig, NewPosition, PositionBatcher, close_drive, create_pool, run_migrations};

fn test_db_config(idle_secs: u64, name: &str) -> DbConfig {
    let raw_host = std::env::var("PGHOST").unwrap_or_else(|_| "localhost".to_owned());
    let (host, socket_dir) = if raw_host.starts_with('/') {
        ("localhost".to_owned(), Some(std::path::PathBuf::from(raw_host)))
    } else {
        (raw_host, None)
    };
    let port = std::env::var("PGPORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(5432);
    let user = std::env::var("PGUSER")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "postgres".to_owned());
    let pass = std::env::var("PGPASSWORD").unwrap_or_default();
    DbConfig {
        host,
        port,
        user,
        pass,
        name: name.to_owned(),
        socket_dir,
        pool_size: 3,
        idle_timeout_secs: idle_secs,
        ..Default::default()
    }
}

async fn reset_test_db() -> PgPool {
    static DB_SEQ: AtomicU64 = AtomicU64::new(0);
    let prefix = std::env::var("PGDATABASE_PREFIX").unwrap_or_else(|_| "teslamate_rs_test".to_owned());
    let db_name = format!(
        "{prefix}_{}_{}",
        std::process::id(),
        DB_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    assert!(
        db_name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "unsafe test db name: {db_name}"
    );

    let admin_cfg = test_db_config(5, "postgres");
    let admin = create_pool(&admin_cfg).await.expect("connect postgres admin");
    sqlx::query(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
    )
    .bind(&db_name)
    .execute(&admin)
    .await
    .ok();
    sqlx::query(&format!("DROP DATABASE IF EXISTS {db_name}"))
        .execute(&admin)
        .await
        .expect("drop scratch db");
    sqlx::query(&format!("CREATE DATABASE {db_name}"))
        .execute(&admin)
        .await
        .expect("create scratch db");
    admin.close().await;

    create_pool(&test_db_config(60, &db_name))
        .await
        .expect("connect scratch db")
}

fn ts(h: u32, m: u32, s: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 6, 1)
        .unwrap()
        .and_hms_opt(h, m, s)
        .unwrap()
}

fn sample_pos(car_id: i16, drive_id: Option<i32>, dt: NaiveDateTime, odo: f64, speed: i16, elev: i16) -> NewPosition {
    NewPosition {
        date: dt,
        latitude: Decimal::new(31230416, 6),
        longitude: Decimal::new(121473701, 6),
        speed: Some(speed),
        power: Some(25),
        odometer: Some(odo),
        ideal_battery_range_km: Some(Decimal::new(40000 - ((odo - 1000.0) * 100.0) as i64, 2)),
        battery_level: Some(80),
        outside_temp: Some(Decimal::new(225, 1)),
        elevation: Some(elev),
        fan_status: Some(2),
        driver_temp_setting: Some(Decimal::new(210, 1)),
        passenger_temp_setting: Some(Decimal::new(210, 1)),
        is_climate_on: Some(true),
        is_rear_defroster_on: Some(false),
        is_front_defroster_on: Some(false),
        car_id,
        drive_id,
        inside_temp: Some(Decimal::new(220, 1)),
        battery_heater: Some(false),
        battery_heater_on: Some(false),
        battery_heater_no_power: Some(false),
        est_battery_range_km: Some(Decimal::new(39000, 2)),
        rated_battery_range_km: Some(Decimal::new(41000 - ((odo - 1000.0) * 100.0) as i64, 2)),
        usable_battery_level: Some(80),
        tpms_pressure_fl: Some(Decimal::new(29, 1)),
        tpms_pressure_fr: Some(Decimal::new(29, 1)),
        tpms_pressure_rl: Some(Decimal::new(29, 1)),
        tpms_pressure_rr: Some(Decimal::new(29, 1)),
    }
}

#[tokio::test]
async fn ecto_migrations_batching_analytics_and_scale_to_zero() {
    let pool = reset_test_db().await;

    // 1. Ecto migrations runner & idempotency
    let applied_1 = run_migrations(&pool).await.expect("first migration run");
    assert_eq!(applied_1, 109, "expected all 109 Ecto migrations");
    let applied_2 = run_migrations(&pool).await.expect("idempotent migration run");
    assert_eq!(applied_2, 0, "second migration run must apply 0");

    // Verify _sqlx_migrations was NEVER created
    let (sqlx_table_count,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM information_schema.tables WHERE table_name = '_sqlx_migrations'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sqlx_table_count, 0, "_sqlx_migrations must never exist");

    // 2. Seed car, geofence, state, drive, and test PositionBatcher micro-batching
    let car = upsert_car(
        &pool,
        &CarUpsert {
            eid: 1001,
            vid: 2001,
            vin: "LRW3E7FA0NC000001".to_owned(),
            name: Some("Model 3 Test".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: Some("LR AWD".to_owned()),
            exterior_color: Some("White".to_owned()),
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE public.cars SET efficiency = 0.15 WHERE id = $1")
        .bind(car.car.id)
        .execute(&pool)
        .await
        .unwrap();

    let gf = create_geofence(
        &pool,
        &GeofenceInput {
            name: "Home".to_owned(),
            latitude: Decimal::new(31230416, 6),
            longitude: Decimal::new(121473701, 6),
            radius: 100,
            cost_per_unit: Some(Decimal::new(6500, 4)), // 0.65 / kWh
            session_fee: Some(Decimal::new(100, 2)),    // 1.00 session fee
            billing_type: BillingType::PerKwh,
        },
    )
    .await
    .unwrap();

    start_state(&pool, car.car.id, StateStatus::Online, ts(8, 0, 0))
        .await
        .unwrap();

    let drive_id = start_drive(&pool, car.car.id, ts(8, 10, 0)).await.unwrap();
    let mut batcher = PositionBatcher::new(pool.clone());

    // Push 14 positions -> buffered, 0 txns yet
    for i in 0..14 {
        let flushed = batcher
            .enqueue(sample_pos(
                car.car.id,
                Some(drive_id),
                ts(8, 10, i * 2),
                1000.0 + (i as f64) * 0.5,
                60,
                10 + (i as i16),
            ))
            .await
            .unwrap();
        assert_eq!(flushed, 0);
    }
    assert_eq!(batcher.pending_len(), 14);
    assert_eq!(batcher.tx_count(), 0);

    // 15th position triggers UNNEST atomic flush
    let flushed = batcher
        .enqueue(sample_pos(
            car.car.id,
            Some(drive_id),
            ts(8, 10, 28),
            1007.0,
            70,
            24,
        ))
        .await
        .unwrap();
    assert_eq!(flushed, 15);
    assert_eq!(batcher.pending_len(), 0);
    assert_eq!(batcher.tx_count(), 1);

    // Push 3 more and explicitly flush (simulating state change / shutdown)
    for i in 15..18 {
        batcher
            .enqueue(sample_pos(
                car.car.id,
                Some(drive_id),
                ts(8, 10, i * 2),
                1000.0 + (i as f64) * 0.5,
                0,
                20,
            ))
            .await
            .unwrap();
    }
    assert_eq!(batcher.pending_len(), 3);
    let flushed_rem = batcher.flush().await.unwrap();
    assert_eq!(flushed_rem, 3);
    assert_eq!(batcher.flushed_rows(), 18);
    assert_eq!(batcher.tx_count(), 2); // 2 txns for 18 rows = 89% reduction

    // 3. Close drive & verify aggregates + geofence match
    let outcome = close_drive(&pool, drive_id).await.unwrap();
    let closed_drive = match outcome {
        CloseDriveOutcome::Closed(d) => d,
        CloseDriveOutcome::Deleted => panic!("expected drive to close"),
    };
    assert_eq!(closed_drive.start_geofence_id, Some(gf.id));
    assert_eq!(closed_drive.end_geofence_id, Some(gf.id));
    assert_eq!(closed_drive.speed_max, Some(70));
    assert!((closed_drive.distance.unwrap() - 8.5).abs() < 1e-6);

    // Short drive (< 0.01 km) must be deleted by close_drive
    let short_drive_id = start_drive(&pool, car.car.id, ts(9, 0, 0)).await.unwrap();
    batcher
        .enqueue(sample_pos(car.car.id, Some(short_drive_id), ts(9, 0, 0), 1008.5, 5, 10))
        .await
        .unwrap();
    batcher
        .enqueue(sample_pos(car.car.id, Some(short_drive_id), ts(9, 0, 5), 1008.501, 0, 10))
        .await
        .unwrap();
    batcher.flush().await.unwrap();
    assert_eq!(
        close_drive(&pool, short_drive_id).await.unwrap(),
        CloseDriveOutcome::Deleted
    );

    // 4. Columnar drive telemetry SoA query
    let telemetry = get_drive_telemetry(&pool, drive_id).await.unwrap();
    assert_eq!(telemetry.ts.len(), 18);
    assert_eq!(telemetry.speed.len(), 18);
    assert_eq!(telemetry.elev.len(), 18);

    // 5. Drives list query
    let drives_list = list_drives(
        &pool,
        &DrivesFilter {
            car_id: car.car.id,
            from: ts(0, 0, 0),
            to: ts(23, 59, 59),
            length_unit: LengthUnit::Km,
            temperature_unit: TemperatureUnit::Celsius,
            preferred_range: PreferredRange::Rated,
            min_distance: Decimal::ZERO,
            min_speed: Decimal::ZERO,
            geofence_ids: None,
            location: None,
            efficiency_mode: "slope-adjusted".to_owned(),
            sort_by: None,
            sort_dir: None,
            include_reduced_range: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(drives_list.len(), 1);
    assert_eq!(drives_list[0].drive_id, Some(drive_id));

    // 6. Charging process + cost calculation + inline cost update + columnar charge curve + battery health + efficiency
    let charge_pos_id = batcher
        .insert_immediate(sample_pos(car.car.id, None, ts(14, 0, 0), 1008.5, 0, 10))
        .await
        .unwrap();
    let cp = start_charging_process(&pool, car.car.id, charge_pos_id, ts(14, 0, 0), None, Some(gf.id))
        .await
        .unwrap();

    for step in 0..3 {
        insert_charge(
            &pool,
            cp.id,
            &NewCharge {
                date: ts(14, step * 15, 0),
                battery_heater_on: Some(false),
                battery_level: Some(50 + (step as i16) * 15),
                usable_battery_level: Some(50 + (step as i16) * 15),
                charge_energy_added: Decimal::new((step as i64) * 1000, 2),
                charger_actual_current: Some(16),
                charger_phases: Some(3),
                charger_pilot_current: Some(16),
                charger_power: 11,
                charger_voltage: Some(230),
                fast_charger_present: Some(false),
                conn_charge_cable: Some("IEC".to_owned()),
                fast_charger_brand: None,
                fast_charger_type: None,
                ideal_battery_range_km: Decimal::new(25000 + (step as i64) * 6000, 2),
                rated_battery_range_km: Some(Decimal::new(25000 + (step as i64) * 6000, 2)),
                not_enough_power_to_heat: Some(false),
                outside_temp: Some(Decimal::new(200, 1)),
                battery_heater: Some(false),
                battery_heater_no_power: Some(false),
            },
        )
        .await
        .unwrap();
    }

    let completed_cp = complete_charging_process(&pool, cp.id).await.unwrap();
    assert_eq!(completed_cp.duration_min, Some(30));
    assert!(completed_cp.cost.is_some());

    let updated_cost = update_charge_cost(&pool, cp.id, Some(Decimal::new(1999, 2)), None)
        .await
        .unwrap();
    assert_eq!(updated_cost, Decimal::new(1999, 2));

    let charge_curve = get_charge_telemetry(&pool, cp.id).await.unwrap();
    assert_eq!(charge_curve.ts.len(), 3);

    start_state(&pool, car.car.id, StateStatus::Asleep, ts(8, 25, 0))
        .await
        .unwrap();

    let health = get_battery_health(&pool, car.car.id, PreferredRange::Rated)
        .await
        .unwrap();
    assert_eq!(health.points.len(), 1);

    let eff = get_efficiency_by_temp(&pool, car.car.id, PreferredRange::Rated)
        .await
        .unwrap();
    assert_eq!(eff.len(), 1);

    // 7. Scale-to-zero pool verification (short 1s idle timeout drops pool size to 0)
    let (cur_db,): (String,) = sqlx::query_as("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    pool.close().await;
    let zero_pool = create_pool(&test_db_config(1, &cur_db)).await.unwrap();
    let (one,): (i32,) = sqlx::query_as("SELECT 1").fetch_one(&zero_pool).await.unwrap();
    assert_eq!(one, 1);
    assert!(zero_pool.size() >= 1);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(
        zero_pool.size(),
        0,
        "idle connections must scale back to 0 during sleep"
    );
    zero_pool.close().await;
}

async fn reset_named_test_db(db_name: &str) -> PgPool {
    assert!(
        db_name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "unsafe test db name: {db_name}"
    );
    let admin_cfg = test_db_config(5, "postgres");
    let admin = create_pool(&admin_cfg).await.expect("connect postgres admin");
    sqlx::query(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
    )
    .bind(db_name)
    .execute(&admin)
    .await
    .ok();
    sqlx::query(&format!("DROP DATABASE IF EXISTS {db_name}"))
        .execute(&admin)
        .await
        .expect("drop scratch db");
    sqlx::query(&format!("CREATE DATABASE {db_name}"))
        .execute(&admin)
        .await
        .expect("create scratch db");
    admin.close().await;

    create_pool(&test_db_config(60, db_name))
        .await
        .expect("connect scratch db")
}

#[tokio::test]
async fn drivelens_snapshot_terrain_efficiency_checkpoints_and_analytics() {
    use chrono::Duration as ChronoDuration;
    use tm_db::analytics::{
        get_battery_health_v2, get_day_timeline, get_drive_speed_bands, get_footprint,
        get_frequent_places, get_monthly_report,
    };
    use tm_db::queries::{
        CarSettingsPatch, TerrainStatus, add_terrain_elevation, create_or_resume_import_run,
        finish_import_run, finish_update, get_latest_import_run, get_latest_vehicle_snapshot,
        get_positions_without_elevation, get_terrain_elevation_drives, list_cars_with_settings,
        list_completed_import_files, mark_import_file_checkpoint, recalculate_efficiency,
        record_import_rejection, start_update, update_car_settings,
    };

    let pool = reset_named_test_db("teslamate_rs_test_drivelens").await;
    run_migrations(&pool).await.unwrap();

    let car = upsert_car(
        &pool,
        &CarUpsert {
            eid: 5001,
            vid: 6001,
            vin: "LRW3E7FA0NC009999".to_owned(),
            name: Some("DriveLens Test".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: Some("LR AWD".to_owned()),
            exterior_color: Some("Blue".to_owned()),
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();
    let car_id = car.car.id;

    // 1. CarSettingsPatch: set, preserve (None), clear (Some(None))
    let updated = update_car_settings(
        &pool,
        car_id,
        &CarSettingsPatch {
            usable_kwh_new: Some(Some(Decimal::new(7850, 2))),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.usable_kwh_new, Some(Decimal::new(7850, 2)));

    let preserved = update_car_settings(
        &pool,
        car_id,
        &CarSettingsPatch {
            enabled: Some(true),
            usable_kwh_new: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(preserved.usable_kwh_new, Some(Decimal::new(7850, 2)));

    let cars = list_cars_with_settings(&pool).await.unwrap();
    assert_eq!(cars[0].settings.usable_kwh_new, Some(Decimal::new(7850, 2)));

    let cleared = update_car_settings(
        &pool,
        car_id,
        &CarSettingsPatch {
            usable_kwh_new: Some(None),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared.usable_kwh_new, None);

    // Re-set usable_kwh_new = 80.00 for battery health v2 test later
    update_car_settings(
        &pool,
        car_id,
        &CarSettingsPatch {
            usable_kwh_new: Some(Some(Decimal::new(8000, 2))),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // 2. LatestVehicleSnapshot (partial index + separate TPMS + state + sw_version)
    assert!(get_latest_vehicle_snapshot(&pool, car_id).await.unwrap().is_none());

    let mut batcher = PositionBatcher::new(pool.clone());
    let base_dt = NaiveDate::from_ymd_opt(2026, 6, 15)
        .unwrap()
        .and_hms_opt(8, 0, 0)
        .unwrap();

    // Older polled position (ideal_battery_range_km IS NOT NULL)
    let mut polled = sample_pos(car_id, None, base_dt, 1050.0, 0, 15);
    polled.odometer = Some(10000.0);
    polled.ideal_battery_range_km = Some(Decimal::new(40000, 2));
    polled.rated_battery_range_km = Some(Decimal::new(41000, 2));
    polled.tpms_pressure_fl = Some(Decimal::new(29, 1));
    batcher.insert_immediate(polled).await.unwrap();

    // Newer streaming position (ideal_battery_range_km IS NULL, newer TPMS)
    let mut streamed = sample_pos(
        car_id,
        None,
        base_dt + ChronoDuration::minutes(5),
        1052.0,
        65,
        20,
    );
    streamed.odometer = Some(10002.0);
    streamed.ideal_battery_range_km = None;
    streamed.rated_battery_range_km = None;
    streamed.tpms_pressure_fl = Some(Decimal::new(28, 1));
    batcher.insert_immediate(streamed).await.unwrap();

    start_state(&pool, car_id, StateStatus::Asleep, base_dt - ChronoDuration::hours(2))
        .await
        .unwrap();
    start_state(&pool, car_id, StateStatus::Online, base_dt)
        .await
        .unwrap();
    let upd = start_update(&pool, car_id, base_dt - ChronoDuration::days(5))
        .await
        .unwrap();
    finish_update(&pool, upd.id, "2026.12.1", base_dt - ChronoDuration::days(5))
        .await
        .unwrap();

    let snap = get_latest_vehicle_snapshot(&pool, car_id)
        .await
        .unwrap()
        .expect("snapshot exists");
    assert_eq!(snap.date, base_dt);
    assert_eq!(snap.ideal_battery_range_km, Some(400.0));
    assert_eq!(snap.tpms_pressure_fl, Some(2.8));
    assert_eq!(snap.state.as_deref(), Some("online"));
    assert_eq!(snap.state_since, Some(base_dt));
    assert_eq!(snap.sw_version.as_deref(), Some("2026.12.1"));

    // 3. Geofence, drives (speed bands + terrain + footprint + places) & charges (efficiency + battery health v2)
    let gf = create_geofence(
        &pool,
        &GeofenceInput {
            name: "Home".to_owned(),
            latitude: Decimal::new(31230416, 6),
            longitude: Decimal::new(121473701, 6),
            radius: 200,
            cost_per_unit: Some(Decimal::new(6000, 4)),
            session_fee: None,
            billing_type: BillingType::PerKwh,
        },
    )
    .await
    .unwrap();

    // Drive 1: 2026-06-15 08:10..08:20 across multiple speed bands, with missing elevations
    let d1_start = base_dt + ChronoDuration::minutes(10);
    let d1_id = start_drive(&pool, car_id, d1_start).await.unwrap();
    let speeds = [20i16, 60, 90, 110, 130, 0];
    for (idx, &spd) in speeds.iter().enumerate() {
        let mut p = sample_pos(
            car_id,
            Some(d1_id),
            d1_start + ChronoDuration::seconds((idx as i64) * 120),
            1000.0 + (idx as f64) * 2.0,
            spd,
            10,
        );
        p.odometer = Some(10000.0 + (idx as f64) * 2.0);
        p.latitude = Decimal::new(31230416 + (idx as i64) * 5000, 6);
        p.longitude = Decimal::new(121473701 + (idx as i64) * 5000, 6);
        p.power = Some(30);
        p.elevation = None;
        batcher.enqueue(p).await.unwrap();
    }
    batcher.flush().await.unwrap();
    let d1_closed = match close_drive(&pool, d1_id).await.unwrap() {
        CloseDriveOutcome::Closed(d) => d,
        CloseDriveOutcome::Deleted => panic!("d1 should close"),
    };
    assert_eq!(d1_closed.start_geofence_id, Some(gf.id));

    // Verify speed bands
    let bands = get_drive_speed_bands(&pool, d1_id).await.unwrap();
    assert_eq!(bands.bands.len(), 5);
    let pct_sum: f64 = bands.bands.iter().map(|b| b.distance_pct).sum();
    assert!((pct_sum - 100.0).abs() < 1.0);
    assert!(bands.bands[4].distance_km > 0.0); // 120+ band

    // Verify terrain queue & backfill
    let t_drives = get_terrain_elevation_drives(&pool, Some(base_dt + ChronoDuration::days(1)))
        .await
        .unwrap();
    assert!(t_drives.iter().any(|d| d.id == d1_id && d.end_date.is_some()));

    let missing = get_positions_without_elevation(&pool, d1_id).await.unwrap();
    assert_eq!(missing.len(), 6);

    add_terrain_elevation(&pool, d1_id, &[], TerrainStatus::Failed, Some(base_dt))
        .await
        .unwrap();
    let t_drives_queued =
        get_terrain_elevation_drives(&pool, Some(base_dt + ChronoDuration::days(30)))
            .await
            .unwrap();
    assert!(t_drives_queued.iter().any(|d| d.id == d1_id && d.queued));

    let elev_updates: Vec<(i64, i16)> = missing
        .iter()
        .enumerate()
        .map(|(i, m)| (m.id, (i as i16) * 10))
        .collect();
    add_terrain_elevation(
        &pool,
        d1_id,
        &elev_updates,
        TerrainStatus::Complete,
        Some(base_dt),
    )
    .await
    .unwrap();
    assert!(
        get_positions_without_elevation(&pool, d1_id)
            .await
            .unwrap()
            .is_empty()
    );
    let (ascent,): (Option<i16>,) = sqlx::query_as("SELECT ascent FROM public.drives WHERE id = $1")
        .bind(d1_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(ascent, Some(50));

    // Seed 2 charging processes in May & June for efficiency recalculation + battery health v2 + monthly report
    let charge_dates = [
        NaiveDate::from_ymd_opt(2026, 5, 10)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap(),
        NaiveDate::from_ymd_opt(2026, 6, 1)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap(),
        NaiveDate::from_ymd_opt(2026, 6, 18)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap(),
    ];

    for (idx, c_dt) in charge_dates.iter().enumerate() {
        let mut cpos = sample_pos(
            car_id,
            None,
            *c_dt,
            10000.0 + (idx as f64) * 5000.0,
            0,
            10,
        );
        cpos.ideal_battery_range_km = Some(Decimal::new(35000, 2));
        cpos.rated_battery_range_km = Some(Decimal::new(35000, 2));
        let pos_id = batcher.insert_immediate(cpos).await.unwrap();
        let cp = start_charging_process(
            &pool,
            car_id,
            pos_id,
            *c_dt,
            None,
            if idx == 2 { None } else { Some(gf.id) },
        )
        .await
        .unwrap();

        let end_range = 400 - (idx as i64) * 10;
        let start_range = end_range - 100;
        for step in 0..2 {
            let is_end = step == 1;
            insert_charge(
                &pool,
                cp.id,
                &NewCharge {
                    date: *c_dt + ChronoDuration::minutes((step as i64) * 20),
                    battery_heater_on: Some(false),
                    battery_level: Some(if is_end { 80 } else { 55 }),
                    usable_battery_level: Some(if is_end { 80 } else { 55 }),
                    charge_energy_added: Decimal::new(if is_end { 1500 } else { 0 }, 2),
                    charger_actual_current: Some(16),
                    charger_phases: Some(3),
                    charger_pilot_current: Some(16),
                    charger_power: if idx == 2 { 150 } else { 11 },
                    charger_voltage: Some(230),
                    fast_charger_present: Some(idx == 2),
                    conn_charge_cable: Some("IEC".to_owned()),
                    fast_charger_brand: if idx == 2 {
                        Some("Tesla".to_owned())
                    } else {
                        None
                    },
                    fast_charger_type: if idx == 2 {
                        Some("Tesla".to_owned())
                    } else {
                        None
                    },
                    ideal_battery_range_km: Decimal::new(
                        (if is_end { end_range } else { start_range }) * 100,
                        2,
                    ),
                    rated_battery_range_km: Some(Decimal::new(
                        (if is_end { end_range } else { start_range }) * 100,
                        2,
                    )),
                    not_enough_power_to_heat: Some(false),
                    outside_temp: Some(Decimal::new(200, 1)),
                    battery_heater: Some(false),
                    battery_heater_no_power: Some(false),
                },
            )
            .await
            .unwrap();
        }
        complete_charging_process(&pool, cp.id).await.unwrap();
    }

    // Efficiency recalculation (3 charges with 15.0 / 100.0 = 0.15 -> precision 3, threshold 3)
    let eff_factor = recalculate_efficiency(&pool, car_id).await.unwrap();
    assert_eq!(eff_factor, Some(0.15));

    // Battery Health v2
    let health = get_battery_health_v2(&pool, car_id).await.unwrap();
    assert_eq!(health.points.len(), 3);
    assert_eq!(health.usable_kwh_new_custom, Some(80.0));
    assert_eq!(health.usable_capacity_new_kwh, Some(80.0));
    assert_eq!(health.total_energy_added_kwh, 45.0);
    assert_eq!(health.charge_cycles, Some(0.6)); // 45 / 80 = 0.5625 -> 0.6
    assert_eq!(health.half_month_series.len(), 3);
    assert!(health.loss_pct_per_year.is_some());
    assert!(health.projected_80pct_km.is_some());

    // Day Timeline (2026-06-15 UTC+0)
    let timeline = get_day_timeline(
        &pool,
        car_id,
        NaiveDate::from_ymd_opt(2026, 6, 15).unwrap(),
        0,
    )
    .await
    .unwrap();
    assert_eq!(timeline.wakeup_count, 1);
    for win in timeline.segments.windows(2) {
        assert!(
            win[0].end_min <= win[1].start_min + 1e-6,
            "timeline segments must not overlap"
        );
    }
    assert!(timeline.totals_min.driving > 0.0);

    // Monthly Report (2026-06)
    let report = get_monthly_report(&pool, car_id, "2026-06", 0).await.unwrap();
    assert_eq!(report.month, "2026-06");
    assert_eq!(report.overview.drive_count, 1);
    assert_eq!(report.overview.charge_count, 2);
    assert!(report.previous.is_some());
    assert_eq!(report.daily.len(), 30);
    assert_eq!(report.trends_12m.len(), 12);
    assert_eq!(report.records.longest_drive_id, Some(d1_id));
    assert_eq!(report.records.fastest_charge_kw, Some(150.0));

    // Footprint
    let footprint = get_footprint(
        &pool,
        car_id,
        base_dt - ChronoDuration::days(1),
        base_dt + ChronoDuration::days(1),
    )
    .await
    .unwrap();
    assert_eq!(footprint.drives_count, 1);
    assert!(footprint.total_points <= 8000);
    assert_eq!(footprint.segments.len(), 1);

    // Frequent Places
    let places = get_frequent_places(&pool, car_id, None, 10).await.unwrap();
    assert!(!places.is_empty());
    assert_eq!(places[0].name, "Home");
    assert_eq!(places[0].charge_count, 2);

    // 5. Import Checkpoints
    assert!(get_latest_import_run(&pool).await.unwrap().is_none());
    let run1 = create_or_resume_import_run(&pool, "src-key-1", "UTC", Some(car_id))
        .await
        .unwrap();
    let run1_resumed = create_or_resume_import_run(&pool, "src-key-1", "UTC", Some(car_id))
        .await
        .unwrap();
    assert_eq!(run1.id, run1_resumed.id);

    mark_import_file_checkpoint(&pool, run1.id, "2026-06.csv", "sha256-abc")
        .await
        .unwrap();
    let completed = list_completed_import_files(&pool, run1.id).await.unwrap();
    assert_eq!(
        completed,
        vec![("2026-06.csv".to_owned(), "sha256-abc".to_owned())]
    );

    assert!(
        record_import_rejection(
            &pool,
            run1.id,
            "2026-06.csv",
            "sha256-abc",
            42,
            "invalid_date",
            &["Date".to_owned()],
        )
        .await
        .unwrap()
    );
    assert!(
        !record_import_rejection(
            &pool,
            run1.id,
            "2026-06.csv",
            "sha256-abc",
            42,
            "invalid_date",
            &["Date".to_owned()],
        )
        .await
        .unwrap()
    );

    let finished = finish_import_run(&pool, run1.id, "complete").await.unwrap();
    assert_eq!(finished.status, "complete");
    assert_eq!(
        get_latest_import_run(&pool).await.unwrap().map(|r| r.id),
        Some(run1.id)
    );

    pool.close().await;
}

#[tokio::test]
async fn maintenance_merge_repair_delete_and_car_merge() {
    use chrono::Duration as ChronoDuration;
    use tm_db::maintenance::{
        delete_charges, delete_drives, get_maintenance_report, merge_cars, merge_charges,
        merge_drives, repair_orphan_charges, repair_orphan_drives,
    };

    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();

    sqlx::query("DELETE FROM public.cars WHERE eid IN (66001, 66002)")
        .execute(&pool)
        .await
        .unwrap();

    let car1 = upsert_car(
        &pool,
        &CarUpsert {
            eid: 66001,
            vid: 66001,
            vin: "LRW3TESTMAINT0001".to_owned(),
            name: Some("MaintCar1".to_owned()),
            model: Some("Y".to_owned()),
            trim_badging: None,
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();

    let car2 = upsert_car(
        &pool,
        &CarUpsert {
            eid: 66002,
            vid: 66002,
            vin: "LRW3TESTMAINT0002".to_owned(),
            name: Some("MaintCar2".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: None,
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();

    let c1 = car1.car.id;
    let c2 = car2.car.id;
    let mut batcher = PositionBatcher::new(pool.clone());
    let base = NaiveDate::from_ymd_opt(2026, 4, 1)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();

    // Two adjacent split drives (3 min apart, same spot)
    let d1 = start_drive(&pool, c1, base).await.unwrap();
    batcher.insert_immediate(sample_pos(c1, Some(d1), base, 2000.0, 50, 10)).await.unwrap();
    batcher
        .insert_immediate(sample_pos(c1, Some(d1), base + ChronoDuration::minutes(10), 2005.0, 60, 12))
        .await
        .unwrap();
    assert!(matches!(close_drive(&pool, d1).await.unwrap(), CloseDriveOutcome::Closed(_)));

    let d2_start = base + ChronoDuration::minutes(13);
    let d2 = start_drive(&pool, c1, d2_start).await.unwrap();
    batcher.insert_immediate(sample_pos(c1, Some(d2), d2_start, 2005.0, 40, 8)).await.unwrap();
    batcher
        .insert_immediate(sample_pos(c1, Some(d2), d2_start + ChronoDuration::minutes(7), 2012.0, 70, 15))
        .await
        .unwrap();
    assert!(matches!(close_drive(&pool, d2).await.unwrap(), CloseDriveOutcome::Closed(_)));

    // One stale orphan drive (with valid positions) and one empty orphan drive
    let d_orphan = start_drive(&pool, c1, base - ChronoDuration::hours(48)).await.unwrap();
    batcher
        .insert_immediate(sample_pos(
            c1,
            Some(d_orphan),
            base - ChronoDuration::hours(48),
            1990.0,
            20,
            5,
        ))
        .await
        .unwrap();
    batcher
        .insert_immediate(sample_pos(
            c1,
            Some(d_orphan),
            base - ChronoDuration::hours(48) + ChronoDuration::minutes(5),
            1992.0,
            30,
            7,
        ))
        .await
        .unwrap();
    let d_empty = start_drive(&pool, c1, base - ChronoDuration::hours(36)).await.unwrap();

    // One short ghost drive (0.05 km, 0 min)
    let d_short = start_drive(&pool, c1, base - ChronoDuration::hours(10)).await.unwrap();
    batcher
        .insert_immediate(sample_pos(
            c1,
            Some(d_short),
            base - ChronoDuration::hours(10),
            1995.0,
            10,
            2,
        ))
        .await
        .unwrap();
    batcher
        .insert_immediate(sample_pos(
            c1,
            Some(d_short),
            base - ChronoDuration::hours(10) + ChronoDuration::seconds(20),
            1995.05,
            5,
            1,
        ))
        .await
        .unwrap();
    assert!(matches!(close_drive(&pool, d_short).await.unwrap(), CloseDriveOutcome::Closed(_)));

    // Two adjacent split charges (gap 10 min, same spot): 10.0 kWh + 5.0 kWh => merged 15.0 kWh
    let cp1_pos = batcher
        .insert_immediate(sample_pos(c1, None, base + ChronoDuration::hours(1), 2012.0, 0, 0))
        .await
        .unwrap();
    let cp1 = start_charging_process(
        &pool,
        c1,
        cp1_pos,
        base + ChronoDuration::hours(1),
        None,
        None,
    )
    .await
    .unwrap();
    let mut nc = NewCharge {
        date: base + ChronoDuration::hours(1),
        battery_heater_on: Some(false),
        battery_level: Some(40),
        usable_battery_level: Some(40),
        charge_energy_added: Decimal::new(0, 2),
        charger_actual_current: Some(16),
        charger_phases: Some(3),
        charger_pilot_current: Some(16),
        charger_power: 11,
        charger_voltage: Some(230),
        fast_charger_present: Some(false),
        conn_charge_cable: Some("SAE".to_owned()),
        fast_charger_brand: None,
        fast_charger_type: None,
        ideal_battery_range_km: Decimal::new(20000, 2),
        rated_battery_range_km: Some(Decimal::new(20500, 2)),
        not_enough_power_to_heat: Some(false),
        outside_temp: Some(Decimal::new(200, 1)),
        battery_heater: Some(false),
        battery_heater_no_power: Some(false),
    };
    insert_charge(&pool, cp1.id, &nc).await.unwrap();
    nc.date += ChronoDuration::minutes(30);
    nc.charge_energy_added = Decimal::new(1000, 2);
    nc.battery_level = Some(55);
    nc.ideal_battery_range_km = Decimal::new(26500, 2);
    nc.rated_battery_range_km = Some(Decimal::new(27000, 2));
    insert_charge(&pool, cp1.id, &nc).await.unwrap();
    complete_charging_process(&pool, cp1.id).await.unwrap();
    update_charge_cost(&pool, cp1.id, Some(Decimal::new(1200, 2)), None)
        .await
        .unwrap();

    let cp2_start = base + ChronoDuration::hours(1) + ChronoDuration::minutes(40);
    let cp2 = start_charging_process(&pool, c1, cp1_pos, cp2_start, None, None)
        .await
        .unwrap();
    nc.date = cp2_start;
    nc.charge_energy_added = Decimal::new(0, 2);
    insert_charge(&pool, cp2.id, &nc).await.unwrap();
    nc.date = cp2_start + ChronoDuration::minutes(15);
    nc.charge_energy_added = Decimal::new(500, 2);
    nc.battery_level = Some(62);
    nc.ideal_battery_range_km = Decimal::new(29750, 2);
    nc.rated_battery_range_km = Some(Decimal::new(30250, 2));
    insert_charge(&pool, cp2.id, &nc).await.unwrap();
    complete_charging_process(&pool, cp2.id).await.unwrap();
    update_charge_cost(&pool, cp2.id, Some(Decimal::new(600, 2)), None)
        .await
        .unwrap();

    // Empty orphan charge
    let cp_empty = start_charging_process(
        &pool,
        c1,
        cp1_pos,
        base - ChronoDuration::hours(30),
        None,
        None,
    )
    .await
    .unwrap();

    let rep = get_maintenance_report(&pool, c1).await.unwrap();
    assert_eq!(rep.health.orphan_drives_count, 2);
    assert_eq!(rep.health.orphan_charges_count, 1);
    assert_eq!(rep.health.short_drives_count, 1);
    assert!(
        rep.merge_drive_candidates
            .iter()
            .any(|c| c.first_id == d1 && c.second_id == d2)
    );
    assert!(
        rep.merge_charge_candidates
            .iter()
            .any(|c| c.first_id == cp1.id && c.second_id == cp2.id)
    );

    let md = merge_drives(&pool, &[d1, d2]).await.unwrap();
    assert_eq!(md.kept_drive_id, d1);
    assert_eq!(md.merged_count, 2);
    assert!((md.distance_km.unwrap() - 12.0).abs() < 0.01);

    let mc = merge_charges(&pool, &[cp1.id, cp2.id]).await.unwrap();
    assert_eq!(mc.kept_charge_id, cp1.id);
    assert!((mc.energy_added_kwh.unwrap() - 15.0).abs() < 0.05);
    assert!((mc.total_cost.unwrap() - 18.0).abs() < 0.01);

    assert_eq!(repair_orphan_drives(&pool, &[d_orphan, d_empty]).await.unwrap(), (1, 1));
    assert_eq!(repair_orphan_charges(&pool, &[cp_empty.id]).await.unwrap(), (0, 1));
    assert_eq!(delete_drives(&pool, &[d_short]).await.unwrap(), 1);

    let merged_car = merge_cars(&pool, c1, c2, true).await.unwrap();
    assert_eq!(merged_car.moved_drives, 2);
    assert_eq!(merged_car.moved_charges, 1);
    assert!(merged_car.deleted_source);

    assert_eq!(delete_charges(&pool, &[cp1.id]).await.unwrap(), 1);
    sqlx::query("DELETE FROM public.cars WHERE id = $1")
        .bind(c2)
        .execute(&pool)
        .await
        .unwrap();

    pool.close().await;
}

#[tokio::test]
async fn dashboards_stream_close_and_batcher_poison_isolation() {
    use chrono::Duration as ChronoDuration;
    use tm_db::analytics::list_incomplete_records;
    use tm_db::grafana_engine::normalize_dashboard;

    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();

    let car = upsert_car(
        &pool,
        &CarUpsert {
            eid: 66099,
            vid: 66099,
            vin: "LRW3TESTDASH00001".to_owned(),
            name: Some("DashTest".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: None,
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();
    let cid = car.car.id;
    let from = NaiveDate::from_ymd_opt(2026, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();

    let mut batcher = PositionBatcher::new(pool.clone());
    let d_id = start_drive(&pool, cid, from + ChronoDuration::hours(2))
        .await
        .unwrap();
    let mut p1 = sample_pos(cid, Some(d_id), from + ChronoDuration::hours(2), 100.0, 50, 20);
    p1.ideal_battery_range_km = Some(Decimal::new(35000, 2));
    batcher.insert_immediate(p1).await.unwrap();
    let mut p2 = sample_pos(cid, Some(d_id), from + ChronoDuration::hours(3), 120.0, 60, 25);
    p2.ideal_battery_range_km = Some(Decimal::new(33000, 2));
    batcher.insert_immediate(p2).await.unwrap();
    assert!(matches!(
        close_drive(&pool, d_id).await.unwrap(),
        CloseDriveOutcome::Closed(_)
    ));

    // Stream-only drive (ideal_battery_range_km is NULL) must close cleanly rather than delete
    let stream_did = start_drive(&pool, cid, from + ChronoDuration::hours(5))
        .await
        .unwrap();
    let mut sp1 = sample_pos(cid, Some(stream_did), from + ChronoDuration::hours(5), 120.0, 30, 12);
    sp1.ideal_battery_range_km = None;
    sp1.rated_battery_range_km = None;
    let mut sp2 = sample_pos(cid, Some(stream_did), from + ChronoDuration::hours(5) + ChronoDuration::minutes(5), 125.5, 45, 18);
    sp2.ideal_battery_range_km = None;
    sp2.rated_battery_range_km = None;
    batcher.enqueue(sp1).await.unwrap();
    batcher.enqueue(sp2).await.unwrap();
    batcher.flush().await.unwrap();
    let stream_closed = close_drive(&pool, stream_did).await.unwrap();
    assert!(matches!(stream_closed, CloseDriveOutcome::Closed(_)));

    // PositionBatcher isolates a poison row (invalid drive FK -> retried with drive_id=None) without losing valid GPS points
    let poison_ts = from + ChronoDuration::hours(6);
    let ok_pos = sample_pos(cid, None, poison_ts, 126.0, 0, 0);
    let poison_pos = sample_pos(cid, Some(999_999_999), poison_ts, 126.0, 0, 0);
    batcher.enqueue(ok_pos).await.unwrap();
    batcher.enqueue(poison_pos).await.unwrap();
    let inserted = batcher.flush().await.unwrap();
    assert_eq!(inserted, 2);
    assert_eq!(batcher.pending_len(), 0);
    let (total_at_ts, null_drive_at_ts): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE drive_id IS NULL)
         FROM public.positions
         WHERE car_id = $1 AND date = $2",
    )
    .bind(cid)
    .bind(poison_ts)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((total_at_ts, null_drive_at_ts), (2, 2));
    let (bad_fk_count,): (i64,) = sqlx::query_as(
        "SELECT count(*) FROM public.positions WHERE car_id = $1 AND drive_id = 999999999",
    )
    .bind(cid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bad_fk_count, 0);

    start_state(&pool, cid, StateStatus::Online, from + ChronoDuration::hours(1))
        .await
        .unwrap();

    assert!(list_incomplete_records(&pool, cid).await.is_ok());

    let detail = get_drive_telemetry(&pool, d_id).await.unwrap();
    assert_eq!(detail.ts.len(), 2);

    for file in [
        "../../dashboards_builtin/overview.json",
        "../../dashboards_builtin/charging-stats.json",
        "../../dashboards_builtin/drives.json",
        "../../dashboards_builtin/battery-health.json",
        "../../dashboards_builtin/drive-stats.json",
        "../../dashboards_builtin/charge-level.json",
        "../../dashboards_builtin/charges.json",
        "../../dashboards_builtin/statistics.json",
        "../../dashboards_builtin/timeline.json",
        "../../dashboards_builtin/database-info.json",
        "../../dashboards_builtin/efficiency.json",
        "../../dashboards_builtin/visited.json",
        "../../dashboards_builtin/trip.json",
        "../../dashboards_builtin/internal/drive-details.json",
    ] {
        let json_str = std::fs::read_to_string(file).expect(file);
        let raw: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        let norm = normalize_dashboard(&raw, "", "builtin").unwrap();
        let uid = norm.uid.clone();
        let mut vars = std::collections::HashMap::new();
        vars.insert("car_id".to_owned(), cid.to_string());
        if uid == "zm7wN6Zgz" {
            vars.insert("drive_id".to_owned(), "all".to_owned());
        }
        let req = tm_db::grafana_engine::GrafanaQueryRequest {
            from_ms: Some(1_700_000_000_000),
            to_ms: Some(1_900_000_000_000),
            vars,
            tz_offset_mins: Some(480),
            tz_name: Some("America/Los_Angeles".to_owned()),
            panel_ids: None,
        };
        let resp = tm_db::grafana_engine::query_grafana_dashboard(&pool, &norm, &uid, &req)
            .await
            .unwrap();
        assert!(!resp.panels.is_empty(), "{file} returned 0 panels");
        if uid == "RG_DxSmgk" {
            assert!(!resp.panels["1"].frames.is_empty(), "visited panel 1 missing frames");
            for shared_pid in ["11", "12"] {
                let sp = resp.panels.get(shared_pid).expect("visited shared panel present");
                assert_eq!(sp.shared_from_panel_id, Some(1));
                assert!(sp.frames.is_empty(), "visited panel {shared_pid} should reference shared panel 1");
            }
        }
        for (pid, pres) in &resp.panels {
            assert!(
                pres.error.is_none(),
                "{file} panel {pid} failed: {:?}",
                pres.error
            );
        }
    }

    pool.close().await;
}

#[tokio::test]
async fn multi_account_schema_sync_failover_and_merge_cars() {
    use tm_db::accounts::{
        create_account, delete_account, ensure_multi_account_schema, get_primary_account,
        list_accounts, list_car_account_bindings, set_car_account_override, update_account_tokens,
        upsert_car_account_binding,
    };
    use tm_db::maintenance::merge_cars;
    use tm_db::queries::{get_tokens, upsert_car_discovered, upsert_tokens};

    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();

    // 1. Seed legacy private.tokens first, then run ensure_multi_account_schema
    upsert_tokens(&pool, b"legacy_acc_1", b"legacy_ref_1")
        .await
        .unwrap();
    ensure_multi_account_schema(&pool).await.unwrap();

    // Ensure official schema_migrations count strictly stays at 109
    let mig_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public.schema_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(mig_count, 109);

    let primary = get_primary_account(&pool).await.unwrap().expect("seeded primary");
    assert_eq!(primary.access.as_deref(), Some(b"legacy_acc_1".as_slice()));

    // 2. Simulate official TeslaMate updating private.tokens to a newer timestamp; re-sync pulls it
    sqlx::query("UPDATE private.tokens SET access = $1, refresh = $2, updated_at = NOW() + interval '5 minutes'")
        .bind(b"newer_official_acc".as_slice())
        .bind(b"newer_official_ref".as_slice())
        .execute(&pool)
        .await
        .unwrap();
    ensure_multi_account_schema(&pool).await.unwrap();
    let pulled = get_primary_account(&pool).await.unwrap().unwrap();
    assert_eq!(pulled.access.as_deref(), Some(b"newer_official_acc".as_slice()));

    // 3. Updating primary writes through to private.tokens
    update_account_tokens(&pool, pulled.id, "cn", b"rs_acc_1", b"rs_ref_1")
        .await
        .unwrap();
    let legacy = get_tokens(&pool).await.unwrap().unwrap();
    assert_eq!(legacy.access.as_deref(), Some(b"rs_acc_1".as_slice()));

    // 4. Create second account & verify primary deletion promotes second account to primary + private.tokens
    let acc2 = create_account(&pool, "Family", "global", b"acc2_tok", b"ref2_tok", true, false)
        .await
        .unwrap();
    assert!(!acc2.is_primary);
    assert!(delete_account(&pool, pulled.id).await.unwrap());
    let new_primary = get_primary_account(&pool).await.unwrap().unwrap();
    assert_eq!(new_primary.id, acc2.id);
    let legacy_after_promote = get_tokens(&pool).await.unwrap().unwrap();
    assert_eq!(legacy_after_promote.access.as_deref(), Some(b"acc2_tok".as_slice()));

    // 5. Shared-VIN dedup preserves existing eid when allow_eid_update=false & override works
    let car_a = upsert_car_discovered(
        &pool,
        &CarUpsert {
            eid: 10001,
            vid: 20001,
            vin: "LRWYGCEK1NC000001".to_owned(),
            name: Some("Shared Y".to_owned()),
            model: Some("modely".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: None,
            exterior_color: Some("PearlWhite".to_owned()),
            spoiler_type: None,
            wheel_type: None,
        },
        true,
    )
    .await
    .unwrap();
    let acc3 = create_account(&pool, "CoDriver", "cn", b"acc3_tok", b"ref3_tok", true, false)
        .await
        .unwrap();
    let car_a_again = upsert_car_discovered(
        &pool,
        &CarUpsert {
            eid: 99999,
            vid: 20001,
            vin: "LRWYGCEK1NC000001".to_owned(),
            name: Some("Shared Y".to_owned()),
            model: Some("modely".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: None,
            exterior_color: Some("PearlWhite".to_owned()),
            spoiler_type: None,
            wheel_type: None,
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(car_a.car.id, car_a_again.car.id);
    assert_eq!(car_a_again.car.eid, 10001);

    upsert_car_account_binding(&pool, car_a.car.id, acc2.id, 10001)
        .await
        .unwrap();
    upsert_car_account_binding(&pool, car_a.car.id, acc3.id, 99999)
        .await
        .unwrap();
    set_car_account_override(&pool, car_a.car.id, Some(acc3.id))
        .await
        .unwrap();
    let bindings = list_car_account_bindings(&pool).await.unwrap();
    assert!(bindings.iter().any(|b| b.account_id == acc3.id && b.manual_override));
    assert!(!bindings.iter().any(|b| b.account_id == acc2.id && b.manual_override));

    // 6. merge_cars cleanly merges car_b into car_a without FK errors on tm_car_accounts
    let car_b = upsert_car_discovered(
        &pool,
        &CarUpsert {
            eid: 50002,
            vid: 60002,
            vin: "LRW3E7FA9NC000002".to_owned(),
            name: Some("Second 3".to_owned()),
            model: Some("model3".to_owned()),
            trim_badging: None,
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
        true,
    )
    .await
    .unwrap();
    upsert_car_account_binding(&pool, car_b.car.id, acc3.id, 50002)
        .await
        .unwrap();
    let merge_res = merge_cars(&pool, car_b.car.id, car_a.car.id, true)
        .await
        .unwrap();
    assert!(merge_res.deleted_source);
    let post_merge_bindings = list_car_account_bindings(&pool).await.unwrap();
    assert!(post_merge_bindings.iter().all(|b| b.car_id != car_b.car.id));
    assert_eq!(list_accounts(&pool).await.unwrap().len(), 2);

    pool.close().await;
}

#[tokio::test]
async fn system_review_regressions_hold() {
    use chrono::Duration as ChronoDuration;
    use rust_decimal::prelude::ToPrimitive;
    use tm_db::maintenance::{
        get_maintenance_report, get_maintenance_report_excluding, merge_charges,
        repair_orphan_charges_excluding, repair_orphan_drives_excluding,
    };
    use tm_db::tariffs::{
        TariffRuleInput, apply_tou_cost_for_charge_in_tz, ensure_tou_tariff_schema,
        replace_geofence_tariffs,
    };

    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();
    ensure_tou_tariff_schema(&pool).await.unwrap();

    let cws = upsert_car(
        &pool,
        &CarUpsert {
            eid: 70001,
            vid: 80001,
            vin: "LRW3SYSTEMREVIEW1".to_owned(),
            name: Some("AuditEV".to_owned()),
            model: Some("modelY".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();
    let cid = cws.car.id;

    // Issue #4: Long-running open drive (>6h) and charge (>24h) with fresh samples or active actor IDs
    let now = Utc::now().naive_utc();
    let active_drv_id = start_drive(&pool, cid, now - ChronoDuration::hours(7))
        .await
        .unwrap();
    let mut batcher = PositionBatcher::new(pool.clone());
    batcher
        .enqueue(sample_pos(
            cid,
            Some(active_drv_id),
            now - ChronoDuration::hours(7),
            100.0,
            60,
            10,
        ))
        .await
        .unwrap();
    let drv_last_pos = sample_pos(
        cid,
        Some(active_drv_id),
        now - ChronoDuration::minutes(2),
        220.0,
        80,
        15,
    );
    batcher.enqueue(drv_last_pos.clone()).await.unwrap();
    batcher.flush().await.unwrap();
    let pos_id: i32 = sqlx::query_scalar(
        "SELECT id FROM public.positions WHERE car_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(cid)
    .fetch_one(&pool)
    .await
    .unwrap();

    let active_cp = start_charging_process(
        &pool,
        cid,
        pos_id,
        now - ChronoDuration::hours(25),
        None,
        None,
    )
    .await
    .unwrap();
    let nc = NewCharge {
        date: now - ChronoDuration::minutes(5),
        battery_heater_on: Some(false),
        battery_level: Some(72),
        charge_energy_added: Decimal::new(1200, 2),
        charger_actual_current: Some(16),
        charger_phases: Some(3),
        charger_pilot_current: Some(16),
        charger_power: 11,
        charger_voltage: Some(230),
        fast_charger_present: Some(false),
        conn_charge_cable: Some("SAE".to_owned()),
        fast_charger_brand: None,
        fast_charger_type: None,
        ideal_battery_range_km: Decimal::new(32000, 2),
        rated_battery_range_km: Some(Decimal::new(32500, 2)),
        not_enough_power_to_heat: Some(false),
        outside_temp: Some(Decimal::new(200, 1)),
        battery_heater: Some(false),
        battery_heater_no_power: Some(false),
        usable_battery_level: Some(72),
    };
    insert_charge(&pool, active_cp.id, &nc).await.unwrap();

    let rep_live = get_maintenance_report(&pool, cid).await.unwrap();
    assert!(
        rep_live.orphan_drives.iter().all(|d| d.id != active_drv_id),
        "drive with fresh sample must not appear in orphan report"
    );
    assert!(
        rep_live.orphan_charges.iter().all(|c| c.id != active_cp.id),
        "charge with fresh sample must not appear in orphan report"
    );
    assert_eq!(
        repair_orphan_drives_excluding(&pool, &[active_drv_id], &[])
            .await
            .unwrap(),
        (0, 0, 1)
    );
    assert_eq!(
        repair_orphan_charges_excluding(&pool, &[active_cp.id], &[])
            .await
            .unwrap(),
        (0, 0, 1)
    );

    // Also verify active ID exclusion blocks repair even when last sample is >30m old
    let actor_drv_id = start_drive(&pool, cid, now - ChronoDuration::hours(8))
        .await
        .unwrap();
    batcher
        .enqueue(sample_pos(
            cid,
            Some(actor_drv_id),
            now - ChronoDuration::hours(2),
            300.0,
            50,
            10,
        ))
        .await
        .unwrap();
    batcher.flush().await.unwrap();
    let actor_cp = start_charging_process(
        &pool,
        cid,
        pos_id,
        now - ChronoDuration::hours(26),
        None,
        None,
    )
    .await
    .unwrap();
    let mut old_nc = nc.clone();
    old_nc.date = now - ChronoDuration::hours(2);
    insert_charge(&pool, actor_cp.id, &old_nc).await.unwrap();

    let rep_excl = get_maintenance_report_excluding(&pool, cid, &[actor_drv_id], &[actor_cp.id])
        .await
        .unwrap();
    assert!(rep_excl.orphan_drives.iter().all(|d| d.id != actor_drv_id));
    assert!(rep_excl.orphan_charges.iter().all(|c| c.id != actor_cp.id));
    assert_eq!(
        repair_orphan_drives_excluding(&pool, &[actor_drv_id], &[actor_drv_id])
            .await
            .unwrap(),
        (0, 0, 1)
    );
    assert_eq!(
        repair_orphan_charges_excluding(&pool, &[actor_cp.id], &[actor_cp.id])
            .await
            .unwrap(),
        (0, 0, 1)
    );

    // Issue #5: merge_charges without inflating energy_added or integrating inter-session gaps
    let m_base = NaiveDate::from_ymd_opt(2026, 4, 1)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let seg1 = start_charging_process(&pool, cid, pos_id, m_base, None, None)
        .await
        .unwrap();
    let mk_sample = |dt: NaiveDateTime, added_c: i64, pwr: i16| NewCharge {
        date: dt,
        battery_heater_on: Some(false),
        battery_level: Some(50),
        charge_energy_added: Decimal::new(added_c, 2),
        charger_actual_current: None,
        charger_phases: None,
        charger_pilot_current: None,
        charger_power: pwr,
        charger_voltage: None,
        fast_charger_present: Some(false),
        conn_charge_cable: Some("SAE".to_owned()),
        fast_charger_brand: None,
        fast_charger_type: None,
        ideal_battery_range_km: Decimal::new(25000, 2),
        rated_battery_range_km: Some(Decimal::new(25500, 2)),
        not_enough_power_to_heat: Some(false),
        outside_temp: Some(Decimal::new(200, 1)),
        battery_heater: Some(false),
        battery_heater_no_power: Some(false),
        usable_battery_level: Some(50),
    };
    // Segment 1: 30 min at 6 kW, 0 -> 3.00 kWh
    insert_charge(&pool, seg1.id, &mk_sample(m_base, 0, 6))
        .await
        .unwrap();
    insert_charge(&pool, seg1.id, &mk_sample(m_base + ChronoDuration::minutes(30), 300, 6))
        .await
        .unwrap();
    complete_charging_process(&pool, seg1.id).await.unwrap();
    update_charge_cost(&pool, seg1.id, Some(Decimal::new(500, 2)), None)
        .await
        .unwrap();

    // Segment 2 after 10 min idle gap: 30 min at 6 kW, BMS counter 10.00 -> 13.00 kWh
    let s2_t0 = m_base + ChronoDuration::minutes(40);
    let seg2 = start_charging_process(&pool, cid, pos_id, s2_t0, None, None)
        .await
        .unwrap();
    insert_charge(&pool, seg2.id, &mk_sample(s2_t0, 1000, 6))
        .await
        .unwrap();
    insert_charge(&pool, seg2.id, &mk_sample(s2_t0 + ChronoDuration::minutes(30), 1300, 6))
        .await
        .unwrap();
    complete_charging_process(&pool, seg2.id).await.unwrap();
    update_charge_cost(&pool, seg2.id, Some(Decimal::new(700, 2)), None)
        .await
        .unwrap();

    let mc = merge_charges(&pool, &[seg1.id, seg2.id]).await.unwrap();
    assert!((mc.energy_added_kwh.unwrap() - 6.0).abs() < 0.01);
    assert!((mc.total_cost.unwrap() - 12.0).abs() < 0.01);
    let (merged_added, merged_used, merged_cost): (Option<Decimal>, Option<Decimal>, Option<Decimal>) =
        sqlx::query_as(
            "SELECT charge_energy_added, charge_energy_used, cost FROM public.charging_processes WHERE id = $1",
        )
        .bind(seg1.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(merged_added, Some(Decimal::new(600, 2)));
    assert_eq!(merged_used, Some(Decimal::new(600, 2)));
    assert_eq!(merged_cost, Some(Decimal::new(1200, 2)));

    // Segment with mid-session reset 0 -> 3 -> 0 -> 2 (gain 5) merged after 0 -> 4 => 9.00
    let r_base = NaiveDate::from_ymd_opt(2026, 4, 2)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let r1 = start_charging_process(&pool, cid, pos_id, r_base, None, None)
        .await
        .unwrap();
    insert_charge(&pool, r1.id, &mk_sample(r_base, 0, 8)).await.unwrap();
    insert_charge(&pool, r1.id, &mk_sample(r_base + ChronoDuration::minutes(30), 400, 8)).await.unwrap();
    complete_charging_process(&pool, r1.id).await.unwrap();

    let r2_t0 = r_base + ChronoDuration::minutes(40);
    let r2 = start_charging_process(&pool, cid, pos_id, r2_t0, None, None)
        .await
        .unwrap();
    insert_charge(&pool, r2.id, &mk_sample(r2_t0, 0, 6)).await.unwrap();
    insert_charge(&pool, r2.id, &mk_sample(r2_t0 + ChronoDuration::minutes(10), 300, 6)).await.unwrap();
    insert_charge(&pool, r2.id, &mk_sample(r2_t0 + ChronoDuration::minutes(15), 0, 0)).await.unwrap();
    insert_charge(&pool, r2.id, &mk_sample(r2_t0 + ChronoDuration::minutes(25), 200, 6)).await.unwrap();
    complete_charging_process(&pool, r2.id).await.unwrap();
    let mc_reset = merge_charges(&pool, &[r1.id, r2.id]).await.unwrap();
    assert!((mc_reset.energy_added_kwh.unwrap() - 9.0).abs() < 0.01);

    // Issue #7: update_charge_cost rejects empty/negative/zero-energy per-kWh, accepts 0 cost
    assert!(update_charge_cost(&pool, seg1.id, None, None).await.is_err());
    assert!(
        update_charge_cost(&pool, seg1.id, Some(Decimal::new(-100, 2)), None)
            .await
            .is_err()
    );
    assert!(
        update_charge_cost(&pool, seg1.id, None, Some(Decimal::new(-50, 2)))
            .await
            .is_err()
    );
    let zero_cp = start_charging_process(&pool, cid, pos_id, r_base + ChronoDuration::hours(2), None, None)
        .await
        .unwrap();
    assert!(
        update_charge_cost(&pool, zero_cp.id, None, Some(Decimal::new(100, 2)))
            .await
            .is_err()
    );
    assert_eq!(
        update_charge_cost(&pool, zero_cp.id, Some(Decimal::ZERO), None)
            .await
            .unwrap(),
        Decimal::ZERO
    );

    // Issue #6: TOU span splitting across 10:00 boundary + IANA DST zone + invalid TZ rejection
    let gf = create_geofence(
        &pool,
        &GeofenceInput {
            name: "TOU Home".to_owned(),
            latitude: Decimal::new(3123, 2),
            longitude: Decimal::new(12147, 2),
            radius: 100,
            cost_per_unit: Some(Decimal::new(100, 2)),
            session_fee: None,
            billing_type: BillingType::PerKwh,
        },
    )
    .await
    .unwrap();
    replace_geofence_tariffs(
        &pool,
        gf.id,
        &[
            TariffRuleInput {
                label: "Morning".to_owned(),
                start_minute: 0,
                end_minute: 10 * 60,
                cost_per_kwh: 1.0,
                days_mask: 127,
            },
            TariffRuleInput {
                label: "Peak".to_owned(),
                start_minute: 10 * 60,
                end_minute: 23 * 60 + 59,
                cost_per_kwh: 3.0,
                days_mask: 127,
            },
        ],
    )
    .await
    .unwrap();

    let tou_t0 = NaiveDate::from_ymd_opt(2026, 5, 1)
        .unwrap()
        .and_hms_opt(9, 45, 0)
        .unwrap();
    let tou_cp = start_charging_process(&pool, cid, pos_id, tou_t0, None, Some(gf.id))
        .await
        .unwrap();
    insert_charge(&pool, tou_cp.id, &mk_sample(tou_t0, 0, 6))
        .await
        .unwrap();
    insert_charge(
        &pool,
        tou_cp.id,
        &mk_sample(tou_t0 + ChronoDuration::minutes(30), 300, 6),
    )
    .await
    .unwrap();
    complete_charging_process(&pool, tou_cp.id).await.unwrap();
    let tou_cost = apply_tou_cost_for_charge_in_tz(&pool, tou_cp.id, "UTC")
        .await
        .unwrap()
        .unwrap();
    assert!((tou_cost - 6.0).abs() < 0.01, "expected 6.0, got {tou_cost}");

    // DST spring-forward in America/New_York: 2026-03-08 06:30Z -> 07:30Z (2.0 kWh)
    // 06:30Z-07:00Z = 01:30-02:00 EST (rate 1.0); 07:00Z-07:30Z = 03:00-03:30 EDT (rate 5.0) => 6.00
    let dst_gf = create_geofence(
        &pool,
        &GeofenceInput {
            name: "DST Home".to_owned(),
            latitude: Decimal::new(4071, 2),
            longitude: Decimal::new(-7400, 2),
            radius: 100,
            cost_per_unit: Some(Decimal::new(100, 2)),
            session_fee: None,
            billing_type: BillingType::PerKwh,
        },
    )
    .await
    .unwrap();
    replace_geofence_tariffs(
        &pool,
        dst_gf.id,
        &[
            TariffRuleInput {
                label: "PreSpring".to_owned(),
                start_minute: 0,
                end_minute: 2 * 60 + 30,
                cost_per_kwh: 1.0,
                days_mask: 127,
            },
            TariffRuleInput {
                label: "PostSpring".to_owned(),
                start_minute: 2 * 60 + 30,
                end_minute: 12 * 60,
                cost_per_kwh: 5.0,
                days_mask: 127,
            },
        ],
    )
    .await
    .unwrap();
    let dst_t0 = NaiveDate::from_ymd_opt(2026, 3, 8)
        .unwrap()
        .and_hms_opt(6, 30, 0)
        .unwrap();
    let dst_cp = start_charging_process(&pool, cid, pos_id, dst_t0, None, Some(dst_gf.id))
        .await
        .unwrap();
    insert_charge(&pool, dst_cp.id, &mk_sample(dst_t0, 0, 2))
        .await
        .unwrap();
    insert_charge(
        &pool,
        dst_cp.id,
        &mk_sample(dst_t0 + ChronoDuration::minutes(60), 200, 2),
    )
    .await
    .unwrap();
    complete_charging_process(&pool, dst_cp.id).await.unwrap();
    let dst_cost = apply_tou_cost_for_charge_in_tz(&pool, dst_cp.id, "America/New_York")
        .await
        .unwrap()
        .unwrap();
    assert!((dst_cost - 6.0).abs() < 0.01, "expected 6.0, got {dst_cost}");
    assert!(
        apply_tou_cost_for_charge_in_tz(&pool, dst_cp.id, "Mars/Olympus")
            .await
            .is_err()
    );

    // Issue #8: 25,101 positions -> full-timeline extrema sampling in telemetry + complete paginated GPX
    let long_start = NaiveDate::from_ymd_opt(2026, 7, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let long_drv = start_drive(&pool, cid, long_start).await.unwrap();
    let n_pts = 25_101usize;
    let dates: Vec<NaiveDateTime> = (0..n_pts)
        .map(|i| long_start + ChronoDuration::seconds(i as i64))
        .collect();
    let lats: Vec<f64> = (0..n_pts)
        .map(|i| 31.23 + (i as f64) * 1e-5)
        .collect();
    let lons: Vec<f64> = (0..n_pts)
        .map(|i| 121.47 + (i as f64) * 1e-5)
        .collect();
    let speeds: Vec<i32> = (0..n_pts)
        .map(|i| if i == 25_050 { 142 } else { (i % 100) as i32 })
        .collect();
    sqlx::query(
        "INSERT INTO public.positions (car_id, drive_id, date, latitude, longitude, speed, power)
         SELECT $1, $2, d, lat, lon, spd, 20
         FROM unnest($3::timestamp[], $4::float8[], $5::float8[], $6::int4[]) AS v(d, lat, lon, spd)",
    )
    .bind(cid)
    .bind(long_drv)
    .bind(&dates)
    .bind(&lats)
    .bind(&lons)
    .bind(&speeds)
    .execute(&pool)
    .await
    .unwrap();

    let tel = get_drive_telemetry(&pool, long_drv).await.unwrap();
    assert_eq!(tel.total_points, n_pts);
    assert!(tel.sampled);
    assert!(tel.ts.len() <= 20_000);
    assert_eq!(tel.ts[0], dates[0].and_utc().timestamp_millis());
    assert_eq!(
        *tel.ts.last().unwrap(),
        dates[n_pts - 1].and_utc().timestamp_millis()
    );
    assert!(
        tel.speed.contains(&Some(142)),
        "sampled telemetry must preserve tail peak speed 142"
    );

    let (g_cid, g_start, g_end) = get_drive_gpx_meta(&pool, long_drv).await.unwrap().unwrap();
    assert_eq!((g_cid, g_start, g_end), (cid, long_start, None));
    let mut gpx_pts = Vec::new();
    let mut cursor = None;
    loop {
        let page = fetch_drive_gpx_page(&pool, long_drv, g_cid, g_start, g_end, cursor, 2000)
            .await
            .unwrap();
        if page.is_empty() {
            break;
        }
        cursor = page.last().map(|p| (p.date, p.id));
        let full = page.len() == 2000;
        gpx_pts.extend(page);
        if !full {
            break;
        }
    }
    assert_eq!(gpx_pts.len(), n_pts);
    assert_eq!(
        gpx_pts.last().unwrap().ts_ms,
        dates[n_pts - 1].and_utc().timestamp_millis()
    );
    assert!(gpx_pts.windows(2).all(|w| (w[0].date, w[0].id) < (w[1].date, w[1].id)));
    let _ = nc.battery_heater.to_owned();
    let _ = Decimal::ONE.to_f64();

    pool.close().await;
}

#[tokio::test]
async fn v09_extensions_feature_prefs_journeys_places_tokens_and_year_review() {
    use chrono::Datelike;
    use rust_decimal::prelude::FromPrimitive;
    use tm_db::analytics::{get_frequent_places_ext, get_home_summary_ext, get_monthly_report_ext};
    use tm_db::extensions::{
        FeaturePrefsPatch, PlaceOverrideInput, WeatherCacheRow, create_journey,
        create_pairing_code, delete_journey, delete_place_override, ensure_extensions_schema,
        get_cached_weather, get_feature_prefs, get_journey_route, get_year_review, list_journeys,
        patch_feature_prefs, redeem_pairing_code, revoke_device_token, suggest_journeys,
        update_journey, upsert_place_override, upsert_weather_batch, verify_device_token_hash,
    };

    let pool = reset_test_db().await;
    run_migrations(&pool).await.expect("migrations");
    let before_migs: (i64,) = sqlx::query_as("SELECT count(*) FROM public.schema_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();

    // Idempotent schema init never touches public.schema_migrations
    ensure_extensions_schema(&pool).await.expect("ext schema 1");
    ensure_extensions_schema(&pool).await.expect("ext schema 2");
    let after_migs: (i64,) = sqlx::query_as("SELECT count(*) FROM public.schema_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before_migs.0, after_migs.0);

    // Feature prefs defaults & sanitization
    let defaults = get_feature_prefs(&pool).await.unwrap();
    assert!(!defaults.mcp_enabled);
    assert!(!defaults.web_push_enabled);
    assert!(defaults.repark_collapse_enabled);
    let patched = patch_feature_prefs(
        &pool,
        &FeaturePrefsPatch {
            mcp_enabled: Some(true),
            repark_max_gap_min: Some(99),
            home_card_order: Some(vec!["activity".into(), "kpis".into()]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(patched.mcp_enabled);
    assert_eq!(patched.repark_max_gap_min, 60);
    assert_eq!(patched.home_card_order, vec!["activity", "kpis", "temp_efficiency"]);

    // Seed car, geofences, drives, charges
    let cid = upsert_car(
        &pool,
        &CarUpsert {
            eid: 9001,
            vid: 9001,
            vin: "TESTV09VIN0000001".to_owned(),
            name: Some("Suite Car".to_owned()),
            model: Some("Y".to_owned()),
            trim_badging: None,
            marketing_name: None,
            exterior_color: None,
            wheel_type: None,
            spoiler_type: None,
        },
    )
    .await
    .unwrap()
    .car
    .id;
    let gf_home = create_geofence(
        &pool,
        &GeofenceInput {
            name: "Home Base".to_owned(),
            latitude: Decimal::new(312304, 4),
            longitude: Decimal::new(1214737, 4),
            radius: 150,
            cost_per_unit: Some(Decimal::new(50, 2)),
            session_fee: None,
            billing_type: BillingType::PerKwh,
        },
    )
    .await
    .unwrap();
    let gf_sc = create_geofence(
        &pool,
        &GeofenceInput {
            name: "Mall Lot".to_owned(),
            latitude: Decimal::new(312504, 4),
            longitude: Decimal::new(1214937, 4),
            radius: 150,
            cost_per_unit: None,
            session_fee: None,
            billing_type: BillingType::PerKwh,
        },
    )
    .await
    .unwrap();

    // Two-leg journey (>20 km) + one tiny reposition drive 2 min after leg 1
    let mut batcher = PositionBatcher::new(pool.clone());
    let base_day = Utc::now().date_naive() - chrono::Duration::days(5);
    let d1_s = base_day.and_hms_opt(8, 0, 0).unwrap();
    let d1_e = base_day.and_hms_opt(8, 30, 0).unwrap();
    let d2_s = base_day.and_hms_opt(8, 32, 0).unwrap();
    let d2_e = base_day.and_hms_opt(8, 34, 0).unwrap();
    let d3_s = base_day.and_hms_opt(10, 0, 0).unwrap();
    let d3_e = base_day.and_hms_opt(10, 40, 0).unwrap();

    let d1 = start_drive(&pool, cid, d1_s).await.unwrap();
    let p1a = batcher.insert_immediate(sample_pos(cid, Some(d1), d1_s, 1000.0, 40, 10)).await.unwrap();
    let p1b = batcher.insert_immediate(sample_pos(cid, Some(d1), d1_e, 1018.0, 0, 12)).await.unwrap();
    sqlx::query("UPDATE public.drives SET end_date=$2, distance=18.0, duration_min=30, start_position_id=$3, end_position_id=$4, start_ideal_range_km=400, end_ideal_range_km=380, end_geofence_id=$5 WHERE id=$1")
        .bind(d1).bind(d1_e).bind(p1a).bind(p1b).bind(gf_sc.id).execute(&pool).await.unwrap();

    let d2 = start_drive(&pool, cid, d2_s).await.unwrap();
    let p2a = batcher.insert_immediate(sample_pos(cid, Some(d2), d2_s, 1018.0, 10, 12)).await.unwrap();
    let p2b = batcher.insert_immediate(sample_pos(cid, Some(d2), d2_e, 1018.2, 0, 12)).await.unwrap();
    sqlx::query("UPDATE public.drives SET end_date=$2, distance=0.2, duration_min=2, start_position_id=$3, end_position_id=$4, start_ideal_range_km=380, end_ideal_range_km=379.5, end_geofence_id=$5 WHERE id=$1")
        .bind(d2).bind(d2_e).bind(p2a).bind(p2b).bind(gf_sc.id).execute(&pool).await.unwrap();

    let d3 = start_drive(&pool, cid, d3_s).await.unwrap();
    let p3a = batcher.insert_immediate(sample_pos(cid, Some(d3), d3_s, 1018.2, 60, 12)).await.unwrap();
    let p3b = batcher.insert_immediate(sample_pos(cid, Some(d3), d3_e, 1043.2, 0, 18)).await.unwrap();
    sqlx::query("UPDATE public.drives SET end_date=$2, distance=25.0, duration_min=40, start_position_id=$3, end_position_id=$4, start_ideal_range_km=379.5, end_ideal_range_km=352, end_geofence_id=$5 WHERE id=$1")
        .bind(d3).bind(d3_e).bind(p3a).bind(p3b).bind(gf_home.id).execute(&pool).await.unwrap();

    // Seed 3 charging sessions spanning > 1000 km for battery projection fields
    for (idx, (odo, end_km)) in [(1000.0_f64, 420.0_f64), (2500.0, 417.0), (4000.0, 414.0)].into_iter().enumerate() {
        let cs = (base_day - chrono::Duration::days(30 - idx as i64 * 10)).and_hms_opt(22, 0, 0).unwrap();
        let ce = cs + chrono::Duration::hours(2);
        let cp_pos = batcher.insert_immediate(sample_pos(cid, None, cs, odo, 0, 10)).await.unwrap();
        let cp = start_charging_process(&pool, cid, cp_pos, cs, None, Some(if idx == 0 { gf_sc.id } else { gf_home.id }))
            .await
            .unwrap();
        sqlx::query("UPDATE public.charging_processes SET end_date=$2, duration_min=120, charge_energy_added=20.0, charge_energy_used=21.0, start_battery_level=50, end_battery_level=80, end_ideal_range_km=$3, end_rated_range_km=$3, cost=10.0 WHERE id=$1")
            .bind(cp.id).bind(ce).bind(Decimal::from_f64(end_km).unwrap()).execute(&pool).await.unwrap();
    }

    // Re-park collapsing preserves totals while reducing count
    let from = (base_day - chrono::Duration::days(40)).and_hms_opt(0, 0, 0).unwrap();
    let to = (base_day + chrono::Duration::days(2)).and_hms_opt(23, 59, 59).unwrap();
    let raw_home = get_home_summary_ext(&pool, cid, from, to, LengthUnit::Km, PreferredRange::Ideal, None).await.unwrap();
    let col_home = get_home_summary_ext(&pool, cid, from, to, LengthUnit::Km, PreferredRange::Ideal, Some((10, 1.0))).await.unwrap();
    assert_eq!(raw_home.kpi_30d.drive_count, 3);
    assert_eq!(col_home.kpi_30d.drive_count, 2);
    assert!((raw_home.kpi_30d.total_distance - col_home.kpi_30d.total_distance).abs() < 1e-6);
    assert!(col_home.battery.projected_100k_km_pct.is_some());
    assert!(col_home.battery.projected_200k_km_pct.is_some());

    // Place overrides: pin home, alias merge, charge category override
    upsert_place_override(
        &pool,
        &PlaceOverrideInput {
            loc_key: format!("gf:{}", gf_home.id),
            custom_name: Some("My Home".to_owned()),
            pinned_home: true,
            hidden: false,
            charge_category: "home".to_owned(),
        },
    )
    .await
    .unwrap();
    upsert_place_override(
        &pool,
        &PlaceOverrideInput {
            loc_key: format!("gf:{}", gf_sc.id),
            custom_name: None,
            pinned_home: false,
            hidden: false,
            charge_category: "supercharger".to_owned(),
        },
    )
    .await
    .unwrap();
    let places = get_frequent_places_ext(&pool, cid, None, None, 10, Some((10, 1.0)), true, false).await.unwrap();
    assert_eq!(places[0].name, "My Home");
    assert!(places[0].pinned_home);
    let ym = base_day.format("%Y-%m").to_string();
    let rep = get_monthly_report_ext(&pool, cid, &ym, 0, Some((10, 1.0)), true).await.unwrap();
    assert_eq!(rep.overview.drive_count, 2);
    assert!(delete_place_override(&pool, &format!("gf:{}", gf_sc.id)).await.unwrap());

    // Journeys CRUD + suggestions
    let sugs = suggest_journeys(&pool, cid, 6, 20.0).await.unwrap();
    assert!(!sugs.is_empty());
    let jid = create_journey(&pool, cid, "Morning Run", "test", &[d1, d3]).await.unwrap();
    let jlist = list_journeys(&pool, cid, LengthUnit::Km, PreferredRange::Ideal).await.unwrap();
    assert_eq!(jlist.len(), 1);
    assert_eq!(jlist[0].drive_count, 2);
    let route = get_journey_route(&pool, jid).await.unwrap();
    assert!(!route.segments.is_empty());
    assert!(update_journey(&pool, jid, &tm_db::extensions::JourneyPatch { title: Some("Updated Run".into()), notes: None, drive_ids: None }).await.unwrap());
    assert!(delete_journey(&pool, jid).await.unwrap());

    // Weather cache
    let h = base_day.and_hms_opt(8, 0, 0).unwrap();
    upsert_weather_batch(
        &pool,
        &[WeatherCacheRow {
            grid_lat: 312,
            grid_lon: 1215,
            hour_utc: h,
            temp_c: Some(21.5),
            weather_code: Some(1),
            precip_mm: Some(0.0),
            wind_kmh: Some(12.0),
        }],
    )
    .await
    .unwrap();
    let cached = get_cached_weather(&pool, 312, 1215, h).await.unwrap().unwrap();
    assert_eq!(cached.condition, "clear");
    assert_eq!(cached.temp_c, Some(21.5));

    // Device tokens + one-time pairing code redeem
    let exp = Utc::now().naive_utc() + chrono::Duration::minutes(15);
    create_pairing_code(&pool, "Phone", "readonly", "codehash_test_1", exp)
        .await
        .unwrap();
    let redeemed = redeem_pairing_code(&pool, "codehash_test_1", "tmrs_test123", "tokhash_test_1")
        .await
        .unwrap()
        .expect("first redeem succeeds");
    assert!(
        redeem_pairing_code(&pool, "codehash_test_1", "tmrs_test456", "tokhash_test_2")
            .await
            .unwrap()
            .is_none()
    );
    assert!(verify_device_token_hash(&pool, "tokhash_test_1").await.unwrap().is_some());
    assert!(revoke_device_token(&pool, redeemed.id).await.unwrap());
    assert!(verify_device_token_hash(&pool, "tokhash_test_1").await.unwrap().is_none());

    // Year in Review
    let yr = get_year_review(&pool, cid, Some(base_day.year()), 0, Some((10, 1.0)), true).await.unwrap();
    assert_eq!(yr.year, base_day.year());
    assert!(yr.overview.distance_km >= 43.0);
    assert_eq!(yr.monthly.len(), 12);

    pool.close().await;
}

#[tokio::test]
async fn close_drive_pins_same_timestamp_positions_by_insertion_id_upstream_6100() {
    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();

    let car = upsert_car(
        &pool,
        &CarUpsert {
            eid: 6100,
            vid: 61000,
            vin: "5YJ3E1EA1KF006100".to_owned(),
            name: Some("SameDate".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();
    let cid = car.car.id;

    let t0 = ts(0, 0, 10);
    let t1 = ts(0, 0, 15);
    let t2 = ts(0, 0, 20);
    let t3 = ts(0, 0, 25);
    let t4 = ts(0, 0, 30);

    let drive_id = start_drive(&pool, cid, t0).await.unwrap();
    let mut batcher = PositionBatcher::new(pool.clone());

    // Two polls at t0 (00:00:10): first has higher range (402.34) & odo 16000.00, second has 401.53 & odo 16000.02
    let mut p_start1 = sample_pos(cid, Some(drive_id), t0, 16000.00, 24, 10);
    p_start1.elevation = None;
    p_start1.ideal_battery_range_km = Some(Decimal::new(40234, 2));
    p_start1.rated_battery_range_km = Some(Decimal::new(38624, 2));
    batcher.enqueue(p_start1).await.unwrap();

    let mut p_start2 = sample_pos(cid, Some(drive_id), t0, 16000.02, 24, 10);
    p_start2.elevation = None;
    p_start2.ideal_battery_range_km = Some(Decimal::new(40153, 2));
    p_start2.rated_battery_range_km = Some(Decimal::new(38544, 2));
    batcher.enqueue(p_start2).await.unwrap();

    // Streaming frames: 10m@t1 -> (20m@t2, then 10m@t2) -> 20m@t3 => ascent = +10 + 10 = 20m, descent = 10m
    for (dt, odo, elev) in [(t1, 16000.50, 10), (t2, 16001.00, 20), (t2, 16001.00, 10), (t3, 16001.50, 20)] {
        let mut sp = sample_pos(cid, Some(drive_id), dt, odo, 30, elev);
        sp.ideal_battery_range_km = None;
        sp.rated_battery_range_km = None;
        sp.est_battery_range_km = None;
        batcher.enqueue(sp).await.unwrap();
    }

    // Two polls at t4 (00:00:30): first has 400.73, second (P) has 399.92 & odo 16002.50
    let mut p_end1 = sample_pos(cid, Some(drive_id), t4, 16002.40, 24, 20);
    p_end1.elevation = None;
    p_end1.ideal_battery_range_km = Some(Decimal::new(40073, 2));
    p_end1.rated_battery_range_km = Some(Decimal::new(38463, 2));
    batcher.enqueue(p_end1).await.unwrap();

    let mut p_end2 = sample_pos(cid, Some(drive_id), t4, 16002.50, 0, 20);
    p_end2.elevation = None;
    p_end2.latitude = Decimal::new(31250416, 6);
    p_end2.ideal_battery_range_km = Some(Decimal::new(39992, 2));
    p_end2.rated_battery_range_km = Some(Decimal::new(38383, 2));
    batcher.enqueue(p_end2).await.unwrap();

    batcher.flush().await.unwrap();

    let outcome = close_drive(&pool, drive_id).await.unwrap();
    let CloseDriveOutcome::Closed(closed) = outcome else {
        panic!("expected closed drive");
    };
    assert_eq!(closed.start_ideal_range_km, Some(Decimal::new(40234, 2)));
    assert_eq!(closed.end_ideal_range_km, Some(Decimal::new(39992, 2)));
    assert_eq!(closed.start_rated_range_km, Some(Decimal::new(38624, 2)));
    assert_eq!(closed.end_rated_range_km, Some(Decimal::new(38383, 2)));
    assert!((closed.start_km.unwrap() - 16000.00).abs() < 1e-6);
    assert!((closed.end_km.unwrap() - 16002.50).abs() < 1e-6);
    assert!((closed.distance.unwrap() - 2.50).abs() < 1e-6);
    assert_eq!(closed.ascent, Some(20));
    assert_eq!(closed.descent, Some(10));

    pool.close().await;
}

#[tokio::test]
async fn close_drive_saturates_extreme_elevation_at_i16_max_instead_of_zero() {
    use chrono::TimeZone;

    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();
    let cid = upsert_car(
        &pool,
        &CarUpsert {
            eid: 7100,
            vid: 71000,
            vin: "5YJ3E1EA1KF007100".to_owned(),
            name: Some("Everest".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap()
    .car
    .id;
    let mut batcher = PositionBatcher::new(pool.clone());

    let t0 = Utc.with_ymd_and_hms(2026, 7, 1, 0, 0, 0).unwrap().naive_utc();
    let drive_id = tm_db::queries::start_drive(&pool, cid, t0).await.unwrap();

    // Accumulate 40 * +1,000m climbs and 40 * -1,000m descents = 40,000m (> 32,767 i16::MAX).
    let mut cur_t = t0;
    let mut odo = 1_000.0;
    for step in 0..81_i64 {
        let elev = if step % 2 == 0 { 500 } else { 1500 };
        let mut p = sample_pos(cid, Some(drive_id), cur_t, odo, 60, elev);
        p.latitude = Decimal::new(31_230_416 + step * 500, 6);
        batcher.enqueue(p).await.unwrap();
        cur_t += chrono::Duration::seconds(15);
        odo += 1.0;
    }
    batcher.flush().await.unwrap();

    let outcome = close_drive(&pool, drive_id).await.unwrap();
    let CloseDriveOutcome::Closed(closed) = outcome else {
        panic!("expected closed drive");
    };
    assert_eq!(closed.ascent, Some(32767));
    assert_eq!(closed.descent, Some(32767));

    pool.close().await;
}

#[tokio::test]
async fn explain_json_verifies_partial_index_scans_on_hot_grafana_queries() {
    use std::collections::{HashMap, HashSet};
    use tm_db::extensions::ensure_extensions_schema;
    use tm_db::grafana_engine::compile_grafana_sql_with_texts_and_tz;
    use tm_db::grafana_rewrites::optimize_panel_raw_sql;

    fn plan_has_seq_scan_on_positions(node: &serde_json::Value) -> bool {
        let is_seq_positions = node.get("Node Type").and_then(|v| v.as_str()) == Some("Seq Scan")
            && node.get("Relation Name").and_then(|v| v.as_str()) == Some("positions");
        if is_seq_positions {
            return true;
        }
        if let Some(plans) = node.get("Plans").and_then(|v| v.as_array()) {
            return plans.iter().any(plan_has_seq_scan_on_positions);
        }
        false
    }

    let pool = reset_test_db().await;
    run_migrations(&pool).await.unwrap();
    ensure_extensions_schema(&pool).await.unwrap();
    let cid = upsert_car(
        &pool,
        &CarUpsert {
            eid: 7200,
            vid: 72000,
            vin: "5YJ3E1EA1KF007200".to_owned(),
            name: Some("ExplainCar".to_owned()),
            model: Some("Y".to_owned()),
            trim_badging: Some("74D".to_owned()),
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap()
    .car
    .id;

    let mut vars = HashMap::new();
    vars.insert("car_id".to_owned(), cid.to_string());
    vars.insert("length_unit".to_owned(), "km".to_owned());
    vars.insert("alternative_length_unit".to_owned(), "m".to_owned());
    vars.insert("temp_unit".to_owned(), "C".to_owned());
    vars.insert("preferred_range".to_owned(), "ideal".to_owned());
    vars.insert("bucket_width".to_owned(), "7200".to_owned());
    vars.insert("include_average_percentiles".to_owned(), "1".to_owned());
    vars.insert("days_moving_average_percentiles".to_owned(), "60".to_owned());
    vars.insert("min_dist".to_owned(), "0".to_owned());
    vars.insert("min_speed".to_owned(), "0".to_owned());
    vars.insert("geofence".to_owned(), "-1".to_owned());
    vars.insert("efficiency".to_owned(), "slope-adjusted".to_owned());

    let mut texts = HashMap::new();
    texts.insert("bucket_width".to_owned(), "2h".to_owned());

    let from_ms = 1_700_000_000_000_i64;
    let span_ms = 365 * 86_400_000_i64;
    let to_ms = from_ms + span_ms;

    let cases = [
        ("../../dashboards_builtin/charge-level.json", "WopVO_mgz", 2_i64, "A"),
        ("../../dashboards_builtin/charge-level.json", "WopVO_mgz", 2_i64, "C"),
        ("../../dashboards_builtin/trip.json", "FkUpJpQZk", 6_i64, "A"),
        ("../../dashboards_builtin/trip.json", "FkUpJpQZk", 8_i64, "A"),
        ("../../dashboards_builtin/trip.json", "FkUpJpQZk", 42_i64, "A"),
        ("../../dashboards_builtin/temperatures.json", "teslamate-temperatures", 3_i64, "A"),
        ("../../dashboards_builtin/temperatures.json", "teslamate-temperatures", 8_i64, "A"),
        ("../../dashboards_builtin/visited.json", "RG_DxSmgk", 10_i64, "Positions"),
        ("../../dashboards_builtin/drives.json", "Y8upc6ZRk", 2_i64, "A"),
    ];

    let mut tx = pool.begin().await.unwrap();
    // Force planner to reveal whether index paths exist even on tiny test table cardinality.
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("SET LOCAL TimeZone = 'UTC'")
        .execute(&mut *tx)
        .await
        .unwrap();

    for (file, uid, pid, ref_id) in cases {
        let raw_dash: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let norm = tm_db::grafana_engine::normalize_dashboard(&raw_dash, "", "builtin").unwrap();
        let panel = norm.panels.iter().find(|p| p.id == pid).unwrap();
        let target = panel.targets.iter().find(|t| t.ref_id == ref_id).unwrap();
        let rewritten = optimize_panel_raw_sql(uid, pid, ref_id, span_ms, &target.raw_sql);
        let compiled = compile_grafana_sql_with_texts_and_tz(
            &rewritten,
            from_ms,
            to_ms,
            480,
            &vars,
            &texts,
            &HashSet::new(),
            Some("America/Los_Angeles"),
        );
        let explain_sql = format!("EXPLAIN (FORMAT JSON) {compiled}");
        let plan_json: serde_json::Value = sqlx::query_scalar(&explain_sql)
            .fetch_one(&mut *tx)
            .await
            .unwrap_or_else(|e| panic!("{uid} P{pid}{ref_id} EXPLAIN failed: {e}\nSQL={compiled}"));
        assert!(
            !plan_has_seq_scan_on_positions(&plan_json[0]["Plan"]),
            "{uid} P{pid}{ref_id} fell back to Seq Scan on positions: {plan_json}"
        );
    }

    let _ = tx.rollback().await;
    pool.close().await;
}

#[tokio::test]
#[ignore = "on-demand read-only 1-year cold benchmark against an existing teslamate database"]
async fn bench_live_readonly_1y_dashboards() {
    use std::collections::HashMap;
    use std::time::Instant;
    use tm_db::create_analytics_pool;
    use tm_db::grafana_engine::{GrafanaQueryRequest, normalize_dashboard, query_grafana_dashboard};

    let db_name = std::env::var("BENCH_DB").unwrap_or_else(|_| "teslamate".to_owned());
    let mut cfg = test_db_config(30, &db_name);
    cfg.pool_size = 4;
    let pool = create_analytics_pool(&cfg).await.expect("connect bench db");

    let pos_count: i64 = sqlx::query_scalar("SELECT reltuples::bigint FROM pg_class WHERE oid = 'public.positions'::regclass")
        .fetch_one(&pool)
        .await
        .unwrap_or(0);
    let cars: Vec<(i16,)> = sqlx::query_as("SELECT id FROM public.cars ORDER BY id ASC")
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
    println!("=== Live Read-Only 1Y Cold Benchmark (positions ~ {pos_count} rows, cars={cars:?}) ===");

    let now_ms = Utc::now().timestamp_millis();
    let from_ms = now_ms - 365 * 86_400_000;

    let cases = [
        ("../../dashboards_builtin/charge-level.json", "Charge Level"),
        ("../../dashboards_builtin/trip.json", "Trip"),
        ("../../dashboards_builtin/temperatures.json", "Temperatures"),
        ("../../dashboards_builtin/visited.json", "Visited"),
        ("../../dashboards_builtin/drives.json", "Drives"),
        ("../../dashboards_builtin/tire-pressure.json", "Tire Pressure"),
        ("../../dashboards_builtin/timeline.json", "Timeline"),
    ];

    for (cid,) in cars {
    println!("--- car_id={cid} ---");
    for (file, label) in cases {
        let raw_dash: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        let norm = normalize_dashboard(&raw_dash, "", "builtin").unwrap();
        let mut vars = HashMap::new();
        vars.insert("car_id".to_owned(), cid.to_string());
        let req = GrafanaQueryRequest {
            from_ms: Some(from_ms),
            to_ms: Some(now_ms),
            vars,
            tz_offset_mins: Some(-480),
            tz_name: Some("Asia/Shanghai".to_owned()),
            panel_ids: None,
        };
        let t0 = Instant::now();
        let resp = query_grafana_dashboard(&pool, &norm, &norm.uid, &req)
            .await
            .unwrap();
        let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let json_bytes = serde_json::to_vec(&resp).unwrap().len();
        for (pid, p) in &resp.panels {
            assert!(
                p.error.is_none(),
                "{label} ({}) panel {pid} failed: {:?}",
                norm.uid,
                p.error
            );
        }
        println!(
            "  {label:15} ({:23}) -> {:7.2} ms | {:9} B",
            norm.uid, wall_ms, json_bytes
        );
    }
    }

    pool.close().await;
}
