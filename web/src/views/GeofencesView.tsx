import { useState } from 'preact/hooks';
import { api, Geofence, VehicleSummary } from '../lib/api';
import { OsmMap } from '../components/GrafanaWidgets';

interface Props {
  geofences: Geofence[];
  summaries: Record<string, VehicleSummary>;
  onNavigateHome: () => void;
  onUpdated: () => Promise<void>;
}

const EMPTY_FORM: Omit<Geofence, 'id'> = {
  name: '',
  latitude: 31.2304,
  longitude: 121.4737,
  radius: 100,
  cost_per_unit: null,
  session_fee: null,
  billing_type: 'per_kwh',
};

export function GeofencesView({ geofences, summaries, onNavigateHome, onUpdated }: Props) {
  const firstSummary = Object.values(summaries)[0];
  const [editId, setEditId] = useState<number | null>(null);
  const [form, setForm] = useState<Omit<Geofence, 'id'>>(() => ({
    ...EMPTY_FORM,
    latitude: firstSummary?.latitude ?? EMPTY_FORM.latitude,
    longitude: firstSummary?.longitude ?? EMPTY_FORM.longitude,
  }));
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  function startNew() {
    setEditId(null);
    setForm({
      ...EMPTY_FORM,
      latitude: firstSummary?.latitude ?? EMPTY_FORM.latitude,
      longitude: firstSummary?.longitude ?? EMPTY_FORM.longitude,
    });
  }

  function startEdit(g: Geofence) {
    setEditId(g.id);
    setForm({
      name: g.name,
      latitude: g.latitude,
      longitude: g.longitude,
      radius: g.radius,
      cost_per_unit: g.cost_per_unit,
      session_fee: g.session_fee,
      billing_type: g.billing_type,
    });
  }

  async function submitForm(e: Event) {
    e.preventDefault();
    if (!form.name.trim()) {
      setMsg('Geofence name is required.');
      return;
    }
    setBusy(true);
    setMsg(null);
    try {
      if (editId == null) {
        await api.createGeofence(form);
        setMsg(`Created "${form.name}"`);
      } else {
        await api.updateGeofence(editId, form);
        setMsg(`Updated "${form.name}"`);
      }
      await onUpdated();
      startNew();
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  async function removeGeofence(g: Geofence) {
    if (!confirm(`Delete geo-fence "${g.name}"?`)) return;
    setBusy(true);
    setMsg(null);
    try {
      await api.deleteGeofence(g.id);
      if (editId === g.id) startNew();
      await onUpdated();
      setMsg(`Deleted "${g.name}"`);
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <nav class="breadcrumb" aria-label="breadcrumbs">
        <ul>
          <li><a onClick={onNavigateHome}>Home</a></li>
          <li class="is-active"><a aria-current="page">Geo-Fences</a></li>
        </ul>
      </nav>

      <div class="title-with-addon">
        <h1 class="title is-4 mb-0">Geo-Fences</h1>
        {editId != null && (
          <button type="button" class="button is-small is-link is-light" onClick={startNew}>
            + Create New Geo-Fence
          </button>
        )}
      </div>

      {msg && <div class="notification is-info is-light is-size-7 py-2">{msg}</div>}

      <div class="columns">
        <div class="column is-5">
          <div class="box p-0" style={{ overflow: 'hidden' }}>
            <OsmMap
              center={[form.latitude, form.longitude]}
              zoom={15}
              height={260}
              circleMeters={form.radius}
              clickable
              showGcjToggle
              onClickCoord={(lat, lon) =>
                setForm((prev) => ({
                  ...prev,
                  latitude: Number(lat.toFixed(6)),
                  longitude: Number(lon.toFixed(6)),
                }))
              }
            />
            <div class="px-3 py-2 is-size-7 has-text-grey">
              Click map to set WGS-84 coordinates (GCJ-02 clicks convert automatically).
            </div>
          </div>

          <form class="box" onSubmit={submitForm}>
            <h2 class="title is-6 mb-3">
              {editId == null ? 'New Geo-Fence' : `Edit Geo-Fence #${editId}`}
            </h2>

            <div class="field">
              <label class="label is-small">Name</label>
              <div class="control">
                <input
                  type="text"
                  required
                  class="input is-small"
                  value={form.name}
                  placeholder="Home / Work / Supercharger"
                  onInput={(e) => setForm({ ...form, name: (e.target as HTMLInputElement).value })}
                />
              </div>
            </div>

            <div class="columns is-mobile mb-0">
              <div class="column pb-1">
                <div class="field">
                  <label class="label is-small">Latitude</label>
                  <input
                    type="number"
                    step="any"
                    required
                    class="input is-small is-tabular"
                    value={form.latitude}
                    onInput={(e) => setForm({ ...form, latitude: Number((e.target as HTMLInputElement).value) })}
                  />
                </div>
              </div>
              <div class="column pb-1">
                <div class="field">
                  <label class="label is-small">Longitude</label>
                  <input
                    type="number"
                    step="any"
                    required
                    class="input is-small is-tabular"
                    value={form.longitude}
                    onInput={(e) => setForm({ ...form, longitude: Number((e.target as HTMLInputElement).value) })}
                  />
                </div>
              </div>
            </div>

            <div class="field">
              <label class="label is-small">Radius: {form.radius} m</label>
              <input
                type="range"
                min="25"
                max="1000"
                step="5"
                style={{ width: '100%' }}
                value={form.radius}
                onInput={(e) => setForm({ ...form, radius: Number((e.target as HTMLInputElement).value) })}
              />
            </div>

            <div class="columns is-mobile mb-2">
              <div class="column">
                <label class="label is-small">Billing</label>
                <div class="select is-small is-fullwidth">
                  <select
                    value={form.billing_type}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        billing_type: (e.target as HTMLSelectElement).value as 'per_kwh' | 'per_minute',
                      })
                    }
                  >
                    <option value="per_kwh">Per kWh</option>
                    <option value="per_minute">Per min</option>
                  </select>
                </div>
              </div>
              <div class="column">
                <label class="label is-small">Cost / unit</label>
                <input
                  type="number"
                  step="any"
                  class="input is-small is-tabular"
                  value={form.cost_per_unit ?? ''}
                  placeholder="0.00"
                  onInput={(e) => {
                    const v = (e.target as HTMLInputElement).value;
                    setForm({ ...form, cost_per_unit: v === '' ? null : Number(v) });
                  }}
                />
              </div>
              <div class="column">
                <label class="label is-small">Session fee</label>
                <input
                  type="number"
                  step="any"
                  class="input is-small is-tabular"
                  value={form.session_fee ?? ''}
                  placeholder="0.00"
                  onInput={(e) => {
                    const v = (e.target as HTMLInputElement).value;
                    setForm({ ...form, session_fee: v === '' ? null : Number(v) });
                  }}
                />
              </div>
            </div>

            <div class="buttons">
              <button type="submit" disabled={busy} class={`button is-small is-link ${busy ? 'is-loading' : ''}`}>
                {editId == null ? 'Create' : 'Save'}
              </button>
              {editId != null && (
                <button type="button" class="button is-small" onClick={startNew}>
                  Cancel
                </button>
              )}
            </div>
          </form>
        </div>

        <div class="column is-7">
          <div class="box gf-table-wrap" tabIndex={0}>
            <table class="table is-striped is-hoverable is-fullwidth is-narrow is-size-7 tm-resp-table">
              <thead>
                <tr>
                  <th>Name</th>
                  <th>Position</th>
                  <th>Radius</th>
                  <th>Cost</th>
                  <th class="has-text-right">Actions</th>
                </tr>
              </thead>
              <tbody>
                {geofences.length === 0 && (
                  <tr>
                    <td colSpan={5} class="has-text-centered has-text-grey py-4">
                      No geo-fences configured yet.
                    </td>
                  </tr>
                )}
                {geofences.map((g) => (
                  <tr key={g.id}>
                    <td data-label="Name"><strong>{g.name}</strong></td>
                    <td data-label="Position" class="is-tabular">
                      {g.latitude.toFixed(5)}, {g.longitude.toFixed(5)}
                    </td>
                    <td data-label="Radius">{g.radius} m</td>
                    <td data-label="Cost" class="is-tabular">
                      {g.cost_per_unit != null
                        ? `${g.cost_per_unit.toFixed(3)} / ${g.billing_type === 'per_minute' ? 'min' : 'kWh'}`
                        : '—'}
                      {g.session_fee ? ` + ${g.session_fee.toFixed(2)}` : ''}
                    </td>
                    <td data-label="Actions" class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                      <button type="button" class="button is-small is-light mr-1" onClick={() => startEdit(g)}>
                        Edit
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        class="button is-small is-danger is-light"
                        onClick={() => removeGeofence(g)}
                      >
                        Delete
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
}
