UPDATE public.trips SET efficiency = 1.0 / efficiency WHERE efficiency IS NOT NULL;
