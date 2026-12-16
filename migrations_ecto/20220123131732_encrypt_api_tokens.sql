ALTER TABLE public.tokens
    ADD COLUMN encrypted_refresh bytea,
    ADD COLUMN encrypted_access bytea;
ALTER TABLE public.tokens
    DROP COLUMN access,
    DROP COLUMN refresh;
ALTER TABLE public.tokens RENAME COLUMN encrypted_access TO access;
ALTER TABLE public.tokens RENAME COLUMN encrypted_refresh TO refresh;
