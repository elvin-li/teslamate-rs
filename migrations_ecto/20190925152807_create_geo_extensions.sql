CREATE EXTENSION IF NOT EXISTS cube WITH SCHEMA public;
CREATE EXTENSION IF NOT EXISTS earthdistance WITH SCHEMA public;
CREATE INDEX geofences__earth_box_ll_to_earth_latitude_longitude_radius_index
    ON public.geofences ((public.earth_box(public.ll_to_earth(latitude, longitude), radius)));
