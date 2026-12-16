DROP INDEX IF EXISTS public.positions_drive_id_date_index;
DROP INDEX IF EXISTS public.positions_date_index;
CREATE INDEX positions_date_timestamp_minmax_multi_ops_index
    ON public.positions USING brin (date timestamp_minmax_multi_ops) WITH (autosummarize = true, pages_per_range = 64);
CREATE INDEX positions_drive_id_date_timestamp_minmax_multi_ops_index
    ON public.positions USING brin (drive_id, date timestamp_minmax_multi_ops) WITH (autosummarize = true, pages_per_range = 64);
