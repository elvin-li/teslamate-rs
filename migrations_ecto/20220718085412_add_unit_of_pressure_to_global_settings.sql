CREATE TYPE public.unit_of_pressure AS ENUM ('bar', 'psi');
ALTER TABLE public.settings ADD COLUMN unit_of_pressure public.unit_of_pressure DEFAULT 'bar' NOT NULL;
