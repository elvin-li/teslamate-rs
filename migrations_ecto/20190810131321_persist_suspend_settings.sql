ALTER TABLE public.settings
    ADD COLUMN suspend_min integer DEFAULT 12 NOT NULL,
    ADD COLUMN suspend_after_idle_min integer DEFAULT 15 NOT NULL;
