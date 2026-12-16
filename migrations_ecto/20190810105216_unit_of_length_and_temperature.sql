CREATE TYPE public.length AS ENUM ('km', 'mi');
CREATE TYPE public.temperature AS ENUM ('C', 'F');
ALTER TABLE public.settings
    ADD COLUMN unit_of_length public.length DEFAULT 'km' NOT NULL,
    ADD COLUMN unit_of_temperature public.temperature DEFAULT 'C' NOT NULL;
UPDATE public.settings SET
    unit_of_length = CASE WHEN use_imperial_units THEN 'mi'::public.length ELSE 'km'::public.length END,
    unit_of_temperature = CASE WHEN use_imperial_units THEN 'F'::public.temperature ELSE 'C'::public.temperature END;
ALTER TABLE public.settings DROP COLUMN use_imperial_units;
