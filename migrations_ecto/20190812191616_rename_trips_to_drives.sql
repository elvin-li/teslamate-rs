ALTER TABLE public.trips RENAME TO drives;
ALTER TABLE public.positions RENAME COLUMN trip_id TO drive_id;
ALTER INDEX public.positions_trip_id_index RENAME TO positions_drive_id_index;
ALTER TABLE public.positions RENAME CONSTRAINT positions_trip_id_fkey TO positions_drive_id_fkey;
