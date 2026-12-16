import { useEffect, useRef, useState } from 'preact/hooks';
import {
  BackupsStatusResponse,
  BackupVerifyResult,
  CarInfo,
  dataApi,
  MaintenanceReport,
} from '../lib/api';
import { Lang, t } from '../lib/i18n';

interface Props {
  carId: number;
  cars: CarInfo[];
  lang?: Lang;
  onCarsChanged?: () => void;
}

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function fmtUnix(sec: number): string {
  if (!sec) return '—';
  const d = new Date(sec * 1000);
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function DataManagementView({ carId, cars, lang = 'en', onCarsChanged }: Props) {
  const [backups, setBackups] = useState<BackupsStatusResponse | null>(null);
  const [report, setReport] = useState<MaintenanceReport | null>(null);
  const [verifyMap, setVerifyMap] = useState<Record<string, BackupVerifyResult>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [selectedShort, setSelectedShort] = useState<number[]>([]);
  const [srcCar, setSrcCar] = useState<number>(cars[0]?.car.id ?? carId);
  const [dstCar, setDstCar] = useState<number>(cars[1]?.car.id ?? carId);
  const [deleteSourceCar, setDeleteSourceCar] = useState(true);
  const [confirmText, setConfirmText] = useState('');
  const [pendingAction, setPendingAction] = useState<{
    title: string;
    detail: string;
    requirePhrase?: string;
    run: () => Promise<void>;
  } | null>(null);
  const dlgRef = useRef<HTMLDialogElement>(null);

  async function refreshAll() {
    const [b, r] = await Promise.all([
      dataApi.backups().catch(() => null),
      dataApi.maintenanceReport(carId).catch(() => null),
    ]);
    if (b) setBackups(b);
    if (r) {
      setReport(r);
      setSelectedShort([]);
    }
  }

  useEffect(() => {
    refreshAll();
  }, [carId]);

  useEffect(() => {
    if (!backups?.running) return;
    const t = window.setInterval(() => {
      dataApi.backups().then(setBackups).catch(() => {});
    }, 2500);
    return () => clearInterval(t);
  }, [backups?.running]);

  function askConfirm(
    title: string,
    detail: string,
    run: () => Promise<void>,
    requirePhrase?: string
  ) {
    setConfirmText('');
    setPendingAction({ title, detail, requirePhrase, run });
    setTimeout(() => dlgRef.current?.showModal(), 0);
  }

  async function confirmExecute() {
    if (!pendingAction) return;
    const act = pendingAction;
    dlgRef.current?.close();
    setPendingAction(null);
    setBusy('modal');
    try {
      await act.run();
    } catch (e) {
      setNotice(`Operation failed: ${(e as Error).message}`);
    } finally {
      setBusy(null);
    }
  }

  async function handleCreateBackup() {
    setBusy('backup');
    try {
      const res = await dataApi.createBackup();
      setBackups(res);
    } catch (e) {
      setNotice(`Backup start failed: ${(e as Error).message}`);
    } finally {
      setBusy(null);
    }
  }

  async function handleVerify(filename: string) {
    setBusy(`verify:${filename}`);
    try {
      const res = await dataApi.verifyBackup(filename);
      setVerifyMap((m) => ({ ...m, [filename]: res }));
      setNotice(
        res.ok
          ? `${filename} verified (${fmtBytes(res.uncompressed_bytes)} uncompressed)`
          : `${filename} verification failed: ${res.message}`
      );
    } catch (e) {
      setNotice(`Verify failed: ${(e as Error).message}`);
    } finally {
      setBusy(null);
    }
  }

  function toggleShort(id: number) {
    setSelectedShort((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  }

  return (
    <div>
      {notice && (
        <div class="notification is-info is-light is-size-7 py-2">
          <button type="button" class="delete" onClick={() => setNotice(null)} />
          {notice}
        </div>
      )}

      {report && (
        <div class="box">
          <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
            <div>
              <h3 class="title is-6 mb-1">{t(lang, 'dm.health_title')}</h3>
              <p class="is-size-7 has-text-grey">
                DB: {fmtBytes(report.health.database_bytes)} · {lang === 'zh' ? '孤立行程' : 'Orphan drives'}: {report.health.orphan_drives_count} · {lang === 'zh' ? '孤立充电' : 'Orphan charges'}:{' '}
                {report.health.orphan_charges_count} · {lang === 'zh' ? '短幽灵行程' : 'Ghost short drives'}: {report.health.short_drives_count}
              </p>
            </div>
            <button type="button" onClick={refreshAll} class="button is-small">
              {t(lang, 'dm.refresh')}
            </button>
          </div>
          <div class="columns is-multiline is-mobile">
            {report.health.tables.slice(0, 4).map((t) => (
              <div key={t.table_name} class="column is-6-mobile is-3-tablet">
                <div class="box py-2 px-3 mb-0">
                  <div class="is-size-7 has-text-grey">{t.table_name}</div>
                  <div class="is-size-6 has-text-weight-semibold is-tabular">
                    {t.row_estimate.toLocaleString()} rows
                  </div>
                  <div class="is-size-7 has-text-grey is-tabular">{fmtBytes(t.total_bytes)}</div>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      <div class="box">
        <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
          <div>
            <h3 class="title is-6 mb-1">{t(lang, 'dm.local_title')}</h3>
            <p class="is-size-7 has-text-grey">
              {backups?.enabled
                ? `Dir: ${backups.backup_dir} · ${
                    backups.schedule_hours > 0 ? `${backups.schedule_hours}h` : lang === 'zh' ? '仅手动' : 'Manual only'
                  } · Keep ${backups.retention_count}`
                : 'BACKUP_DIR not configured'}
            </p>
          </div>
          <button
            type="button"
            disabled={!backups?.enabled || !backups?.pg_dump_available || backups?.running || busy === 'backup'}
            onClick={handleCreateBackup}
            class={`button is-small is-success ${backups?.running ? 'is-loading' : ''}`}
          >
            {t(lang, 'dm.run_local')}
          </button>
        </div>

        {backups?.message && <div class="notification is-light is-size-7 py-2">{backups.message}</div>}

        <div class="gf-table-wrap" tabIndex={0}>
          <table class="table is-striped is-hoverable is-fullwidth is-narrow is-size-7 tm-resp-table">
            <thead>
              <tr>
                <th>Filename</th>
                <th>Size</th>
                <th>Created</th>
                <th>Integrity</th>
                <th class="has-text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {(backups?.files || []).map((f) => {
                const v = verifyMap[f.filename];
                return (
                  <tr key={f.filename}>
                    <td data-label="Filename" class="is-tabular">{f.filename}</td>
                    <td data-label="Size" class="is-tabular">{fmtBytes(f.size_bytes)}</td>
                    <td data-label="Created" class="is-tabular">{fmtUnix(f.modified_unix)}</td>
                    <td data-label="Integrity">
                      {v ? (
                        <span class={`tag is-light ${v.ok ? 'is-success' : 'is-danger'}`}>
                          {v.ok ? `OK (${fmtBytes(v.uncompressed_bytes)})` : 'Failed'}
                        </span>
                      ) : (
                        <span class="has-text-grey">Unverified</span>
                      )}
                    </td>
                    <td data-label="Actions" class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                      <button
                        type="button"
                        disabled={busy === `verify:${f.filename}`}
                        onClick={() => handleVerify(f.filename)}
                        class="button is-small is-light mr-1"
                      >
                        {busy === `verify:${f.filename}` ? 'Verifying…' : 'Verify'}
                      </button>
                      <a
                        href={dataApi.backupDownloadUrl(f.filename)}
                        download={f.filename}
                        class="button is-small is-link is-light mr-1"
                      >
                        Download
                      </a>
                      <button
                        type="button"
                        onClick={() =>
                          askConfirm('Delete Local Backup', `Permanently delete ${f.filename}?`, async () => {
                            const next = await dataApi.deleteBackup(f.filename);
                            setBackups(next);
                            setNotice(`Deleted ${f.filename}`);
                          })
                        }
                        class="button is-small is-danger is-light"
                      >
                        Delete
                      </button>
                    </td>
                  </tr>
                );
              })}
              {(!backups || backups.files.length === 0) && (
                <tr>
                  <td colSpan={5} class="has-text-centered has-text-grey py-4">
                    No local backup files
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      {report && (report.merge_drive_candidates.length > 0 || report.merge_charge_candidates.length > 0) && (
        <div class="box">
          <h3 class="title is-6 mb-3">Suggested Adjacent History Merges</h3>
          <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem' }}>
            {report.merge_drive_candidates.map((c) => (
              <div
                key={`md-${c.first_id}-${c.second_id}`}
                class="box py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center"
                style={{ gap: '0.5rem' }}
              >
                <div class="is-size-7">
                  <strong class="has-text-link">Split Drives #{c.first_id} + #{c.second_id}</strong>{' '}
                  <span class="has-text-grey">
                    (gap {c.gap_min}m{c.gap_meters != null ? ` / ${c.gap_meters}m` : ''} · {c.combined_distance_km} km)
                  </span>
                  <div class="has-text-grey">
                    {c.first_start} → {c.second_end} ({c.start_address || '—'} → {c.end_address || '—'})
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      'Merge Adjacent Drives',
                      `Merge Drive #${c.first_id} and #${c.second_id} and recalculate distance, efficiency, and elevation?`,
                      async () => {
                        const res = await dataApi.mergeDrives([c.first_id, c.second_id]);
                        setNotice(`Merged into Drive #${res.kept_drive_id} (${res.distance_km?.toFixed(2) ?? '—'} km)`);
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-link"
                >
                  Merge Drives
                </button>
              </div>
            ))}

            {report.merge_charge_candidates.map((c) => (
              <div
                key={`mc-${c.first_id}-${c.second_id}`}
                class="box py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center"
                style={{ gap: '0.5rem' }}
              >
                <div class="is-size-7">
                  <strong class="has-text-warning">Split Charges #{c.first_id} + #{c.second_id}</strong>{' '}
                  <span class="has-text-grey">
                    (gap {c.gap_min}m · {c.combined_energy_kwh} kWh · {c.location || 'Unknown'})
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      'Merge Adjacent Charges',
                      `Merge Charge #${c.first_id} and #${c.second_id} and recalculate cost & efficiency?`,
                      async () => {
                        const res = await dataApi.mergeCharges([c.first_id, c.second_id]);
                        setNotice(`Merged into Charge #${res.kept_charge_id} (+${res.energy_added_kwh ?? '—'} kWh)`);
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-warning"
                >
                  Merge Charges
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {report && (report.orphan_drives.length > 0 || report.orphan_charges.length > 0) && (
        <div class="box">
          <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
            <div>
              <h3 class="title is-6 mb-1">Orphan / Unclosed Record Cleanup</h3>
              <p class="is-size-7 has-text-grey">
                Closes drives/charges with recorded points or deletes empty 0-point shells safely.
              </p>
            </div>
            <div class="buttons mb-0">
              {report.orphan_drives.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      'Repair Orphan Drives',
                      `Close/clean ${report.orphan_drives.length} unclosed drive records?`,
                      async () => {
                        const res = await dataApi.repairOrphanDrives(report.orphan_drives.map((d) => d.id));
                        setNotice(`Repaired drives: ${res.closed} closed, ${res.deleted} empty removed`);
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-link mb-0"
                >
                  Repair All Drives ({report.orphan_drives.length})
                </button>
              )}
              {report.orphan_charges.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      'Repair Orphan Charges',
                      `Complete/clean ${report.orphan_charges.length} unclosed charge records?`,
                      async () => {
                        const res = await dataApi.repairOrphanCharges(report.orphan_charges.map((c) => c.id));
                        setNotice(`Repaired charges: ${res.completed} completed, ${res.deleted} empty removed`);
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-warning mb-0"
                >
                  Repair All Charges ({report.orphan_charges.length})
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {report && report.short_drives.length > 0 && (
        <div class="box">
          <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
            <div>
              <h3 class="title is-6 mb-1">Short Ghost Drives (&lt; 0.25 km or 0 min)</h3>
              <p class="is-size-7 has-text-grey">Keeps raw GPS positions while removing empty drive wrappers.</p>
            </div>
            <div class="buttons mb-0">
              <button
                type="button"
                class="button is-small mb-0"
                onClick={() =>
                  setSelectedShort(
                    selectedShort.length === report.short_drives.length
                      ? []
                      : report.short_drives.map((d) => d.id)
                  )
                }
              >
                {selectedShort.length === report.short_drives.length ? 'Clear Selection' : 'Select All'}
              </button>
              <button
                type="button"
                disabled={selectedShort.length === 0}
                onClick={() =>
                  askConfirm(
                    'Delete Short Drives',
                    `Delete ${selectedShort.length} short drive records? (Raw positions remain intact.)`,
                    async () => {
                      const res = await dataApi.deleteDrives(selectedShort);
                      setNotice(`Removed ${res.deleted} short drives`);
                      await refreshAll();
                    }
                  )
                }
                class="button is-small is-danger mb-0"
              >
                Delete Selected ({selectedShort.length})
              </button>
            </div>
          </div>
          <div style={{ maxHeight: '220px', overflowY: 'auto' }}>
            {report.short_drives.map((d) => (
              <label key={d.id} class="is-flex is-justify-content-space-between is-align-items-center py-1 px-2 is-size-7" style={{ cursor: 'pointer' }}>
                <span>
                  <input
                    type="checkbox"
                    class="mr-2"
                    checked={selectedShort.includes(d.id)}
                    onChange={() => toggleShort(d.id)}
                  />
                  #{d.id} · {d.start_date} · <span class="has-text-grey">{d.start_address || '—'}</span>
                </span>
                <span class="is-tabular has-text-grey">
                  {(d.distance_km ?? 0).toFixed(2)} km · {d.duration_min ?? 0}m
                </span>
              </label>
            ))}
          </div>
        </div>
      )}

      {cars.length > 1 && (
        <details class="box">
          <summary class="has-text-weight-semibold is-size-6" style={{ cursor: 'pointer' }}>
            Cross-Vehicle Profile Merge
          </summary>
          <div class="is-flex is-flex-wrap-wrap is-align-items-flex-end mt-3" style={{ gap: '0.75rem' }}>
            <div class="field mb-0">
              <label class="label is-small">Source Vehicle</label>
              <div class="select is-small">
                <select value={srcCar} onChange={(e) => setSrcCar(Number(e.currentTarget.value))}>
                  {cars.map((c) => (
                    <option key={c.car.id} value={c.car.id}>
                      #{c.car.id} {c.car.name || c.car.vin}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <div class="field mb-0">
              <label class="label is-small">Target Vehicle</label>
              <div class="select is-small">
                <select value={dstCar} onChange={(e) => setDstCar(Number(e.currentTarget.value))}>
                  {cars.map((c) => (
                    <option key={c.car.id} value={c.car.id}>
                      #{c.car.id} {c.car.name || c.car.vin}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <label class="checkbox is-size-7 pb-1">
              <input
                type="checkbox"
                class="mr-1"
                checked={deleteSourceCar}
                onChange={(e) => setDeleteSourceCar(e.currentTarget.checked)}
              />
              Delete source profile after merge
            </label>
            <button
              type="button"
              disabled={srcCar === dstCar}
              onClick={() =>
                askConfirm(
                  'Merge Vehicles',
                  `Move all drives, charges, positions, states and updates from Car #${srcCar} to Car #${dstCar}?`,
                  async () => {
                    const res = await dataApi.mergeCars(srcCar, dstCar, deleteSourceCar);
                    setNotice(
                      `Merged ${res.moved_drives} drives, ${res.moved_charges} charges, ${res.moved_positions} positions`
                    );
                    onCarsChanged?.();
                    await refreshAll();
                  },
                  'MERGE'
                )
              }
              class="button is-small is-danger"
            >
              Execute Merge
            </button>
          </div>
        </details>
      )}

      <dialog ref={dlgRef} class="box" style={{ maxWidth: '480px', width: '90vw' }}>
        {pendingAction && (
          <div>
            <h3 class="title is-6 mb-2">{pendingAction.title}</h3>
            <p class="is-size-7 mb-3">{pendingAction.detail}</p>
            {pendingAction.requirePhrase && (
              <input
                type="text"
                class="input is-small mb-3"
                value={confirmText}
                onInput={(e) => setConfirmText(e.currentTarget.value)}
                placeholder={`Type ${pendingAction.requirePhrase} to confirm`}
              />
            )}
            <div class="buttons is-right mb-0">
              <button
                type="button"
                class="button is-small"
                onClick={() => {
                  dlgRef.current?.close();
                  setPendingAction(null);
                }}
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={
                  Boolean(pendingAction.requirePhrase) &&
                  confirmText.trim() !== pendingAction.requirePhrase
                }
                onClick={confirmExecute}
                class="button is-small is-link"
              >
                Confirm
              </button>
            </div>
          </div>
        )}
      </dialog>
    </div>
  );
}
