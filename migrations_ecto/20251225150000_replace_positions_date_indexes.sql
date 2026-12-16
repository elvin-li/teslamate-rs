DROP INDEX IF EXISTS public.positions_drive_id_date_index;
DROP INDEX IF EXISTS public.positions_date_index;
CREATE INDEX positions_date_index ON public.positions USING brin (date);
CREATE INDEX positions_drive_id_date_index ON public.positions USING brin (drive_id, date);
