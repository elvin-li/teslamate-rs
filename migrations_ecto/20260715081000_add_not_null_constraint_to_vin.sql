UPDATE public.cars SET vin = '__legacy_null_vin__:' || id::text WHERE vin IS NULL;
ALTER TABLE public.cars ALTER COLUMN vin SET NOT NULL;
