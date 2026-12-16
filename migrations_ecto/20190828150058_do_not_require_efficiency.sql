ALTER TABLE public.cars
    ALTER COLUMN efficiency DROP NOT NULL,
    ALTER COLUMN model DROP NOT NULL;
ALTER TABLE public.cars RENAME COLUMN version TO trim_badging;
