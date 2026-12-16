UPDATE public.drives d
SET start_position_id = p.start_id, end_position_id = p.end_id
FROM (
    SELECT DISTINCT ON (drive_id)
        drive_id,
        first_value(id) OVER (PARTITION BY drive_id ORDER BY date ASC) AS start_id,
        last_value(id) OVER (PARTITION BY drive_id ORDER BY date ASC RANGE BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING) AS end_id
    FROM public.positions
    WHERE drive_id IS NOT NULL
) p
WHERE d.id = p.drive_id;
