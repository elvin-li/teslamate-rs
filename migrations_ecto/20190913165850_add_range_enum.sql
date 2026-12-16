CREATE TYPE public.range AS ENUM ('ideal', 'rated');
ALTER TABLE public.settings ADD COLUMN preferred_range public.range DEFAULT 'rated' NOT NULL;
