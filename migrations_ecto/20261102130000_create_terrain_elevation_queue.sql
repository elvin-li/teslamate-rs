CREATE TABLE public.terrain_elevation_queue (
    drive_id integer NOT NULL REFERENCES public.drives(id) ON DELETE CASCADE PRIMARY KEY,
    attempted_at timestamp without time zone
);
