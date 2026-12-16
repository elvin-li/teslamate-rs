UPDATE public.drives d
SET
    start_rated_range_km = p.start_r,
    end_rated_range_km = p.end_r
FROM (
    SELECT DISTINCT ON (drive_id)
        drive_id,
        first_value(rated_battery_range_km) OVER (PARTITION BY drive_id ORDER BY date ASC) AS start_r,
        last_value(rated_battery_range_km) OVER (PARTITION BY drive_id ORDER BY date ASC RANGE BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS end_r
    FROM public.positions
    WHERE drive_id IS NOT NULL
) p
WHERE d.id = p.drive_id AND (d.start_rated_range_km IS NULL OR d.end_rated_range_km IS NULL);
