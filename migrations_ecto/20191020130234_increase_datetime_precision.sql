ALTER TABLE public.charging_processes
    ALTER COLUMN start_date TYPE timestamp without time zone,
    ALTER COLUMN end_date TYPE timestamp without time zone;
ALTER TABLE public.drives
    ALTER COLUMN start_date TYPE timestamp without time zone,
    ALTER COLUMN end_date TYPE timestamp without time zone;
ALTER TABLE public.states
    ALTER COLUMN start_date TYPE timestamp without time zone,
    ALTER COLUMN end_date TYPE timestamp without time zone;
ALTER TABLE public.updates
    ALTER COLUMN start_date TYPE timestamp without time zone,
    ALTER COLUMN end_date TYPE timestamp without time zone;
ALTER TABLE public.charges
    ALTER COLUMN date TYPE timestamp without time zone;
ALTER TABLE public.positions
    ALTER COLUMN date TYPE timestamp without time zone;
