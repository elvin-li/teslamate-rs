CREATE INDEX positions_drive_id_date_index ON public.positions (drive_id, date);
DROP INDEX public.positions_drive_id_index;
