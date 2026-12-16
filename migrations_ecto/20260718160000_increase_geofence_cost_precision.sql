ALTER TABLE public.charging_processes ALTER COLUMN cost TYPE numeric(14,2);
ALTER TABLE public.geofences
    ALTER COLUMN cost_per_unit TYPE numeric(9,4),
    ALTER COLUMN session_fee TYPE numeric(14,2);
