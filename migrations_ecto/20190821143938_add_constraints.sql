CREATE UNIQUE INDEX "states_car_id__end_date_IS_NULL_index" ON public.states (car_id, (end_date IS NULL)) WHERE end_date IS NULL;
ALTER TABLE public.states ADD CONSTRAINT positive_duration CHECK (end_date >= start_date);
ALTER TABLE public.updates ADD CONSTRAINT positive_duration CHECK (end_date >= start_date);
