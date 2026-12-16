ALTER TABLE public.settings
    ADD COLUMN req_no_shift_state_reading boolean DEFAULT false NOT NULL,
    ADD COLUMN req_no_temp_reading boolean DEFAULT false NOT NULL,
    ADD COLUMN req_not_unlocked boolean DEFAULT true NOT NULL;
