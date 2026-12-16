ALTER TABLE public.settings ALTER COLUMN suspend_min SET DEFAULT 21;
UPDATE public.settings SET suspend_min = 21 WHERE suspend_min < 21;
