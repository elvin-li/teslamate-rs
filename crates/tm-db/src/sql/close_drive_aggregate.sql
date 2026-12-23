WITH drive_scope AS (
  SELECT car_id, start_date, end_date
  FROM public.drives
  WHERE id = $1
),
scoped_positions AS (
  SELECT p.*
  FROM public.positions p
  CROSS JOIN drive_scope ds
  WHERE p.car_id = ds.car_id
    AND p.date >= ds.start_date - INTERVAL '1 day'
    AND (ds.end_date IS NULL OR p.date <= ds.end_date + INTERVAL '1 hour')
    AND p.drive_id = $1
)
SELECT
  d0.count,
  d0.start_position_id,
  d0.end_position_id,
  d0.outside_temp_avg,
  d0.inside_temp_avg,
  d0.speed_max,
  d0.power_max,
  d0.power_min,
  d0.start_date,
  d0.end_date,
  odo.start_km,
  odo.end_km,
  odo.distance,
  d0.duration_min,
  d1.start_ideal_range_km,
  d1.end_ideal_range_km,
  d1.start_rated_range_km,
  d1.end_rated_range_km,
  e.elevation_gains AS ascent,
  e.elevation_losses AS descent
FROM (
  SELECT
    count(*) OVER w AS count,
    first_value(p.id) OVER w AS start_position_id,
    last_value(p.id) OVER w AS end_position_id,
    avg(p.outside_temp) OVER w AS outside_temp_avg,
    avg(p.inside_temp) OVER w AS inside_temp_avg,
    max(p.speed) OVER w AS speed_max,
    max(p.power) OVER w AS power_max,
    min(p.power) OVER w AS power_min,
    first_value(p.date) OVER w AS start_date,
    last_value(p.date) OVER w AS end_date,
    LEAST(
      GREATEST(
        round(extract(epoch FROM (last_value(p.date) OVER w - first_value(p.date) OVER w)) / 60)::integer,
        0
      ),
      32767
    ) AS duration_min
  FROM scoped_positions p
  WINDOW w AS (
    ORDER BY p.date ASC, p.id ASC
    ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
  )
  LIMIT 1
) AS d0
LEFT JOIN (
  SELECT
    first_value(p.odometer) OVER w AS start_km,
    last_value(p.odometer) OVER w AS end_km,
    last_value(p.odometer) OVER w - first_value(p.odometer) OVER w AS distance
  FROM scoped_positions p
  WHERE p.odometer IS NOT NULL
  WINDOW w AS (
    ORDER BY p.date ASC, p.id ASC
    ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
  )
  LIMIT 1
) AS odo ON true
LEFT JOIN (
  SELECT
    first_value(p.ideal_battery_range_km) OVER w AS start_ideal_range_km,
    last_value(p.ideal_battery_range_km) OVER w AS end_ideal_range_km,
    first_value(p.rated_battery_range_km) OVER w AS start_rated_range_km,
    last_value(p.rated_battery_range_km) OVER w AS end_rated_range_km
  FROM scoped_positions p
  WHERE p.ideal_battery_range_km IS NOT NULL AND p.odometer IS NOT NULL
  WINDOW w AS (
    ORDER BY p.date ASC, p.id ASC
    ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
  )
  LIMIT 1
) AS d1 ON true
LEFT JOIN (
  SELECT
    COALESCE(NULLIF(LEAST(SUM(CASE WHEN p1.elevation_diff > 0 THEN p1.elevation_diff ELSE 0 END), 32768), 32768), 0) AS elevation_gains,
    COALESCE(NULLIF(LEAST(SUM(CASE WHEN p1.elevation_diff < 0 THEN ABS(p1.elevation_diff) ELSE 0 END), 32768), 32768), 0) AS elevation_losses
  FROM (
    SELECT p.elevation::integer - lag(p.elevation::integer) OVER (ORDER BY p.date ASC, p.id ASC) AS elevation_diff
    FROM scoped_positions p
    WHERE p.elevation IS NOT NULL
  ) AS p1
) AS e ON true
