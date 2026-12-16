use std::time::Instant;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use tm_db::analytics::get_drive_telemetry;
use tm_db::queries::{CarUpsert, start_drive, upsert_car};
use tm_db::{DbConfig, NewPosition, PositionBatcher, create_pool, run_migrations};

#[tokio::test]
#[ignore = "explicit 10,000-position benchmark against scratch teslamate_rs_test DB"]
async fn bench_10k_unnest_batching_and_columnar_read() {
    let user = std::env::var("PGUSER")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "postgres".to_owned());
    let pool = create_pool(&DbConfig {
        host: "localhost".to_owned(),
        port: 5432,
        user,
        pass: String::new(),
        name: "teslamate_rs_test".to_owned(),
        pool_size: 3,
        ..Default::default()
    })
    .await
    .expect("connect scratch test db");
    run_migrations(&pool).await.unwrap();

    let car = upsert_car(
        &pool,
        &CarUpsert {
            eid: 99001,
            vid: 99002,
            vin: "LRW3BENCH10000001".to_owned(),
            name: Some("Bench Car".to_owned()),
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

    let base_dt = NaiveDate::from_ymd_opt(2026, 8, 1)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let drive_id = start_drive(&pool, car.car.id, base_dt).await.unwrap();
    let mut batcher = PositionBatcher::new(pool.clone());

    let t_insert = Instant::now();
    for i in 0..10_000i64 {
        batcher
            .enqueue(NewPosition {
                date: base_dt + chrono::Duration::seconds(i),
                latitude: Decimal::new(31230416 + (i % 500), 6),
                longitude: Decimal::new(121473701 + (i % 500), 6),
                speed: Some((60 + (i % 40)) as i16),
                power: Some((15 + (i % 30)) as i16),
                odometer: Some(1000.0 + (i as f64) * 0.02),
                ideal_battery_range_km: Some(Decimal::new(38000 - i, 2)),
                battery_level: Some((85 - (i / 500)) as i16),
                outside_temp: Some(Decimal::new(245, 1)),
                elevation: Some((12 + (i % 20)) as i16),
                fan_status: Some(2),
                driver_temp_setting: Some(Decimal::new(210, 1)),
                passenger_temp_setting: Some(Decimal::new(210, 1)),
                is_climate_on: Some(true),
                is_rear_defroster_on: Some(false),
                is_front_defroster_on: Some(false),
                car_id: car.car.id,
                drive_id: Some(drive_id),
                inside_temp: Some(Decimal::new(220, 1)),
                battery_heater: Some(false),
                battery_heater_on: Some(false),
                battery_heater_no_power: Some(false),
                est_battery_range_km: Some(Decimal::new(37000, 2)),
                rated_battery_range_km: Some(Decimal::new(39000 - i, 2)),
                usable_battery_level: Some((85 - (i / 500)) as i16),
                tpms_pressure_fl: Some(Decimal::new(29, 1)),
                tpms_pressure_fr: Some(Decimal::new(29, 1)),
                tpms_pressure_rl: Some(Decimal::new(29, 1)),
                tpms_pressure_rr: Some(Decimal::new(29, 1)),
            })
            .await
            .unwrap();
    }
    batcher.flush().await.unwrap();
    let insert_ms = t_insert.elapsed().as_secs_f64() * 1000.0;

    let txns = batcher.tx_count();
    let rows = batcher.flushed_rows();
    let reduction_pct = (1.0 - (txns as f64 / rows as f64)) * 100.0;
    assert_eq!(rows, 10_000);
    assert!(reduction_pct >= 80.0, "expected >=80% tx reduction, got {reduction_pct:.2}%");

    let t_read = Instant::now();
    let soa = get_drive_telemetry(&pool, drive_id).await.unwrap();
    let json = serde_json::to_vec(&soa).unwrap();
    let read_ms = t_read.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(soa.ts.len(), 10_000);

    println!(
        "BENCH_10K: rows={rows}, txns={txns}, reduction={reduction_pct:.2}%, insert_ms={insert_ms:.2}, columnar_read_and_json_ms={read_ms:.2}, json_kb={:.2}",
        json.len() as f64 / 1024.0
    );
    pool.close().await;
}
