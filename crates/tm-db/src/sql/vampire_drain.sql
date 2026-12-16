-- Port of the "Vampire Drain" panel SQL aligned with upstream PR #5881 (vampire_drain.sql).
WITH merge AS (
  SELECT
    c.start_date AS start_date,
    c.end_date AS end_date,
    c.start_ideal_range_km AS start_ideal_range_km,
    c.end_ideal_range_km AS end_ideal_range_km,
    c.start_rated_range_km AS start_rated_range_km,
    c.end_rated_range_km AS end_rated_range_km,
    start_battery_level,
    end_battery_level,
    p.usable_battery_level AS start_usable_battery_level,
    NULL::smallint AS end_usable_battery_level,
    p.odometer AS start_km,
    p.odometer AS end_km
  FROM public.charging_processes c
  JOIN public.positions p ON c.position_id = p.id
  WHERE c.car_id = $1 AND start_date BETWEEN $2 AND $3
  UNION
  SELECT
    d.start_date AS start_date,
    d.end_date AS end_date,
    d.start_ideal_range_km AS start_ideal_range_km,
    d.end_ideal_range_km AS end_ideal_range_km,
    d.start_rated_range_km AS start_rated_range_km,
    d.end_rated_range_km AS end_rated_range_km,
    start_position.battery_level AS start_battery_level,
    end_position.battery_level AS end_battery_level,
    start_position.usable_battery_level AS start_usable_battery_level,
    end_position.usable_battery_level AS end_usable_battery_level,
    d.start_km AS start_km,
    d.end_km AS end_km
  FROM public.drives d
  JOIN public.positions start_position ON d.start_position_id = start_position.id
  JOIN public.positions end_position ON d.end_position_id = end_position.id
  WHERE d.car_id = $1 AND start_date BETWEEN $2 AND $3
),
v AS (
  SELECT
    lag(t.end_date) OVER w AS start_date,
    t.start_date AS end_date,
    lag(CASE $5::preferred_range
      WHEN 'ideal' THEN t.end_ideal_range_km
      WHEN 'rated' THEN t.end_rated_range_km
    END) OVER w AS start_range,
    CASE $5::preferred_range
      WHEN 'ideal' THEN t.start_ideal_range_km
      WHEN 'rated' THEN t.start_rated_range_km
    END AS end_range,
    lag(t.end_km) OVER w AS start_km,
    t.start_km AS end_km,
    EXTRACT(EPOCH FROM (t.start_date - lag(t.end_date) OVER w)) AS duration,
    lag(t.end_battery_level) OVER w AS start_battery_level,
    lag(t.end_usable_battery_level) OVER w AS start_usable_battery_level,
    start_battery_level AS end_battery_level,
    start_usable_battery_level AS end_usable_battery_level,
    start_battery_level > COALESCE(start_usable_battery_level, start_battery_level) AS has_reduced_range
  FROM merge t
  WINDOW w AS (ORDER BY t.start_date ASC)
  ORDER BY start_date DESC
)
SELECT
  floor(extract(epoch FROM v.start_date)) * 1000 AS start_date_ts,
  ceil(extract(epoch FROM v.end_date)) * 1000 AS end_date_ts,
  v.start_date,
  v.end_date,
  v.duration,
  coalesce(s_standby.sleep, 0) / v.duration AS standby,
  -greatest(v.start_battery_level - v.end_battery_level, 0) AS soc_diff,
  CASE WHEN has_reduced_range THEN 1 ELSE 0 END AS has_reduced_range,
  public.convert_km(CASE WHEN has_reduced_range THEN NULL ELSE (v.start_range - v.end_range)::numeric END, $6::unit_of_length::text) AS range_diff,
  CASE WHEN has_reduced_range THEN NULL ELSE (v.start_range - v.end_range) * c.efficiency END AS consumption,
  CASE WHEN has_reduced_range THEN NULL ELSE ((v.start_range - v.end_range) * c.efficiency) / (v.duration / 3600) * 1000 END AS avg_power,
  public.convert_km(CASE WHEN has_reduced_range THEN NULL ELSE ((v.start_range - v.end_range) / (v.duration / 3600))::numeric END, $6::unit_of_length::text) AS range_lost_per_hour
FROM v,
  LATERAL (
    SELECT EXTRACT(EPOCH FROM sum(
      LEAST(s.end_date, v.end_date)
      - GREATEST(s.start_date, v.start_date)
    )) AS sleep
    FROM public.states s
    WHERE
      state IN ('asleep', 'offline') AND
      s.start_date < v.end_date AND
      (s.end_date IS NULL OR s.end_date > v.start_date) AND
      s.car_id = $1
  ) s_standby
JOIN public.cars c ON c.id = $1
WHERE
  v.duration > ($4 * 60 * 60)
  AND v.start_range - v.end_range >= 0
  AND v.end_km - v.start_km < 1
ORDER BY v.start_date DESC
