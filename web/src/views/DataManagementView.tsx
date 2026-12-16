import { useEffect, useRef, useState } from 'preact/hooks';
import {
  BackupsStatusResponse,
  BackupVerifyResult,
  CarInfo,
  dataApi,
  MaintenanceReport,
} from '../lib/api';

interface Props {
  carId: number;
  cars: CarInfo[];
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

export function DataManagementView({ carId, cars, onCarsChanged }: Props) {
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
    dlgRef.current?.showModal();
  }

  async function confirmExecute() {
    if (!pendingAction) return;
    if (pendingAction.requirePhrase && confirmText.trim() !== pendingAction.requirePhrase) return;
    const act = pendingAction;
    dlgRef.current?.close();
    setPendingAction(null);
    await act.run();
  }

  async function handleCreateBackup() {
    setBusy('backup');
    try {
      const b = await dataApi.createBackup();
      setBackups(b);
      setNotice('已触发后台 PostgreSQL 压缩备份任务。');
    } catch (e) {
      setNotice(`备份失败: ${(e as Error).message}`);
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
          ? `${filename} 校验通过（解压 ${fmtBytes(res.uncompressed_bytes)}）`
          : `${filename} 校验异常：${res.message}`
      );
    } catch (e) {
      setNotice(`校验失败: ${(e as Error).message}`);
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
    <div class="space-y-4">
      {notice && (
        <div class="rounded-lg border border-sky-500/40 bg-sky-500/10 px-3 py-2 text-xs text-sky-200 flex justify-between items-center gap-2">
          <span>{notice}</span>
          <button type="button" onClick={() => setNotice(null)} class="text-slate-400 hover:text-white cursor-pointer">
            关闭
          </button>
        </div>
      )}

      {/* Database Stats Overview */}
      {report && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 class="text-sm font-semibold text-white">PostgreSQL 库容与数据体检</h2>
              <p class="text-xs text-slate-400 mt-0.5">
                总库体积 {fmtBytes(report.health.database_bytes)} · 孤儿未闭合行程{' '}
                {report.health.orphan_drives_count} · 孤儿充电 {report.health.orphan_charges_count} · 幽灵短行程{' '}
                {report.health.short_drives_count}
              </p>
            </div>
            <button
              type="button"
              onClick={refreshAll}
              class="rounded-lg border border-slate-700 bg-slate-900 hover:bg-slate-800 px-3 py-1.5 text-xs text-slate-200 cursor-pointer"
            >
              刷新体检
            </button>
          </div>
          <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
            {report.health.tables.slice(0, 4).map((t) => (
              <div key={t.table_name} class="rounded-lg border border-slate-800/80 bg-slate-900/60 px-3 py-2">
                <div class="text-slate-400">{t.table_name}</div>
                <div class="text-sm font-semibold text-white tabular-nums mt-0.5">
                  {t.row_estimate.toLocaleString()} 行
                </div>
                <div class="text-[11px] text-slate-500 tabular-nums">{fmtBytes(t.total_bytes)}</div>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Backup Center */}
      <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 class="text-sm font-semibold text-white">数据备份中心</h2>
            <p class="text-xs text-slate-400 mt-0.5">
              {backups?.enabled
                ? `目录 ${backups.backup_dir} · 自动备份 ${backups.schedule_hours > 0 ? `每 ${backups.schedule_hours} 小时` : '仅手动'} · 保留最近 ${backups.retention_count} 份`
                : '未配置 BACKUP_DIR（Docker 请挂载 /backups，HA Add-on 自动使用 /backup/teslamate-rs）'}
            </p>
          </div>
          <button
            type="button"
            disabled={!backups?.enabled || !backups?.pg_dump_available || backups?.running || busy === 'backup'}
            onClick={handleCreateBackup}
            class="rounded-lg bg-emerald-500 disabled:bg-slate-700 disabled:text-slate-400 hover:bg-emerald-400 text-slate-950 font-medium px-3 py-1.5 text-xs cursor-pointer"
          >
            {backups?.running ? '正在备份…' : '立即备份'}
          </button>
        </div>

        {backups?.message && (
          <div class="text-xs text-slate-300 bg-slate-900/70 rounded px-2.5 py-1.5">{backups.message}</div>
        )}

        <div class="table-wrap border border-slate-800 rounded-lg" tabindex={0}>
          <table class="tm-resp-table w-full text-left text-xs">
            <thead class="bg-slate-900/90 text-slate-400">
              <tr>
                <th class="p-2.5">备份文件名</th>
                <th class="p-2.5">大小</th>
                <th class="p-2.5">生成时间</th>
                <th class="p-2.5">完整性</th>
                <th class="p-2.5 text-right">操作</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-slate-800/70">
              {(backups?.files || []).map((f) => {
                const v = verifyMap[f.filename];
                return (
                  <tr key={f.filename}>
                    <td data-label="文件名" class="p-2.5 font-mono text-[11px] text-slate-200">{f.filename}</td>
                    <td data-label="大小" class="p-2.5 tabular-nums">{fmtBytes(f.size_bytes)}</td>
                    <td data-label="时间" class="p-2.5 tabular-nums">{fmtUnix(f.modified_unix)}</td>
                    <td data-label="完整性" class="p-2.5">
                      {v ? (
                        <span class={v.ok ? 'text-emerald-400' : 'text-rose-400'}>
                          {v.ok ? `已验证 (${fmtBytes(v.uncompressed_bytes)})` : '校验失败'}
                        </span>
                      ) : (
                        <span class="text-slate-500">未校验</span>
                      )}
                    </td>
                    <td data-label="操作" class="p-2.5 text-right whitespace-nowrap space-x-2">
                      <button
                        type="button"
                        disabled={busy === `verify:${f.filename}`}
                        onClick={() => handleVerify(f.filename)}
                        class="rounded border border-slate-700 px-2 py-0.5 text-slate-200 hover:bg-slate-800 cursor-pointer"
                      >
                        {busy === `verify:${f.filename}` ? '校验中…' : '校验'}
                      </button>
                      <a
                        href={dataApi.backupDownloadUrl(f.filename)}
                        download={f.filename}
                        class="inline-block rounded border border-sky-500/40 px-2 py-0.5 text-sky-300 hover:bg-sky-500/10"
                      >
                        下载
                      </a>
                      <button
                        type="button"
                        onClick={() =>
                          askConfirm('删除备份文件', `确认永久删除 ${f.filename}？`, async () => {
                            const next = await dataApi.deleteBackup(f.filename);
                            setBackups(next);
                            setNotice(`已删除 ${f.filename}`);
                          })
                        }
                        class="rounded border border-rose-500/40 px-2 py-0.5 text-rose-300 hover:bg-rose-500/10 cursor-pointer"
                      >
                        删除
                      </button>
                    </td>
                  </tr>
                );
              })}
              {(!backups || backups.files.length === 0) && (
                <tr>
                  <td colSpan={5} class="p-4 text-center text-slate-500">暂无备份文件</td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      {/* Intelligent Merge Candidates */}
      {report && (report.merge_drive_candidates.length > 0 || report.merge_charge_candidates.length > 0) && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <h2 class="text-sm font-semibold text-white">智能相邻记录合并建议</h2>
          <div class="space-y-2 text-xs">
            {report.merge_drive_candidates.map((c) => (
              <div
                key={`md-${c.first_id}-${c.second_id}`}
                class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-900/60 px-3 py-2"
              >
                <div>
                  <span class="text-sky-300 font-medium">拆段行程 #{c.first_id} + #{c.second_id}</span>
                  <span class="text-slate-400 ml-2">
                    间隔 {c.gap_min} 分钟{c.gap_meters != null ? ` / ${c.gap_meters} m` : ''} · 合并总里程{' '}
                    {c.combined_distance_km} km
                  </span>
                  <div class="text-slate-500 text-[11px] mt-0.5">
                    {c.first_start} → {c.second_end} ({c.start_address || '—'} → {c.end_address || '—'})
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      '合并相邻行程',
                      `将行程 #${c.first_id} 与 #${c.second_id} 合并为单条行程并重算距离、能耗与高程？`,
                      async () => {
                        const res = await dataApi.mergeDrives([c.first_id, c.second_id]);
                        setNotice(`已合并为行程 #${res.kept_drive_id}（总距离 ${res.distance_km?.toFixed(2) ?? '—'} km）`);
                        await refreshAll();
                      }
                    )
                  }
                  class="rounded bg-sky-500 hover:bg-sky-400 text-slate-950 font-medium px-2.5 py-1 cursor-pointer"
                >
                  一键合并
                </button>
              </div>
            ))}
            {report.merge_charge_candidates.map((c) => (
              <div
                key={`mc-${c.first_id}-${c.second_id}`}
                class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-900/60 px-3 py-2"
              >
                <div>
                  <span class="text-amber-300 font-medium">拆段充电 #{c.first_id} + #{c.second_id}</span>
                  <span class="text-slate-400 ml-2">
                    间隔 {c.gap_min} 分钟 · 合计约 {c.combined_energy_kwh} kWh · {c.location || '未知地点'}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      '合并相邻充电',
                      `将充电 #${c.first_id} 与 #${c.second_id} 连续拼接并重算总电费与车辆能效系数？`,
                      async () => {
                        const res = await dataApi.mergeCharges([c.first_id, c.second_id]);
                        setNotice(`已合并为充电 #${res.kept_charge_id}（充入 ${res.energy_added_kwh ?? '—'} kWh）`);
                        await refreshAll();
                      }
                    )
                  }
                  class="rounded bg-amber-500 hover:bg-amber-400 text-slate-950 font-medium px-2.5 py-1 cursor-pointer"
                >
                  一键合并
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Orphan Drives & Charges Repair */}
      {report && (report.orphan_drives.length > 0 || report.orphan_charges.length > 0) && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 class="text-sm font-semibold text-white">历史未闭合异常记录清理</h2>
              <p class="text-xs text-slate-400">
                自动对有轨迹的异常记录执行官方闭合结算，对 0 轨迹空壳记录安全清理
              </p>
            </div>
            <div class="flex gap-2 text-xs">
              {report.orphan_drives.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      '修复所有孤儿行程',
                      `对 ${report.orphan_drives.length} 条长时间未闭合行程执行 close_drive 结算或空壳删除？`,
                      async () => {
                        const res = await dataApi.repairOrphanDrives(report.orphan_drives.map((d) => d.id));
                        setNotice(`孤儿行程已处理：闭合 ${res.closed} 条，删除空壳 ${res.deleted} 条`);
                        await refreshAll();
                      }
                    )
                  }
                  class="rounded bg-indigo-500 hover:bg-indigo-400 text-white px-2.5 py-1 cursor-pointer"
                >
                  全部修复行程 ({report.orphan_drives.length})
                </button>
              )}
              {report.orphan_charges.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      '修复所有孤儿充电',
                      `对 ${report.orphan_charges.length} 条长时间未闭合充电记录执行结算或删除？`,
                      async () => {
                        const res = await dataApi.repairOrphanCharges(report.orphan_charges.map((c) => c.id));
                        setNotice(`孤儿充电已处理：完成 ${res.completed} 条，删除空壳 ${res.deleted} 条`);
                        await refreshAll();
                      }
                    )
                  }
                  class="rounded bg-amber-500 hover:bg-amber-400 text-slate-950 px-2.5 py-1 cursor-pointer"
                >
                  全部修复充电 ({report.orphan_charges.length})
                </button>
              )}
            </div>
          </div>

          <div class="grid md:grid-cols-2 gap-3 text-xs">
            {report.orphan_drives.slice(0, 12).map((d) => (
              <div key={d.id} class="flex items-center justify-between rounded border border-slate-800 bg-slate-900/60 px-2.5 py-1.5">
                <span>
                  行程 #{d.id} · {d.start_date} · <span class="text-slate-400">{d.positions_count} 点</span>
                </span>
                <button
                  type="button"
                  onClick={async () => {
                    const res = await dataApi.repairOrphanDrives([d.id]);
                    setNotice(`行程 #${d.id}：闭合 ${res.closed}，删除 ${res.deleted}`);
                    await refreshAll();
                  }}
                  class="text-sky-300 hover:underline cursor-pointer"
                >
                  修复
                </button>
              </div>
            ))}
            {report.orphan_charges.slice(0, 12).map((c) => (
              <div key={c.id} class="flex items-center justify-between rounded border border-slate-800 bg-slate-900/60 px-2.5 py-1.5">
                <span>
                  充电 #{c.id} · {c.start_date} · <span class="text-slate-400">{c.charges_count} 样本</span>
                </span>
                <button
                  type="button"
                  onClick={async () => {
                    const res = await dataApi.repairOrphanCharges([c.id]);
                    setNotice(`充电 #${c.id}：完成 ${res.completed}，删除 ${res.deleted}`);
                    await refreshAll();
                  }}
                  class="text-amber-300 hover:underline cursor-pointer"
                >
                  修复
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Ghost Short Drives */}
      {report && report.short_drives.length > 0 && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 class="text-sm font-semibold text-white">极短无效行程清理 (&lt; 0.25 km 或 0 min)</h2>
              <p class="text-xs text-slate-400">保留原 GPS 定位点，仅移除误触发的短行程分段外壳</p>
            </div>
            <div class="flex gap-2 text-xs">
              <button
                type="button"
                onClick={() =>
                  setSelectedShort(
                    selectedShort.length === report.short_drives.length
                      ? []
                      : report.short_drives.map((d) => d.id)
                  )
                }
                class="rounded border border-slate-700 px-2.5 py-1 text-slate-300 hover:bg-slate-800 cursor-pointer"
              >
                {selectedShort.length === report.short_drives.length ? '取消全选' : '全选'}
              </button>
              <button
                type="button"
                disabled={selectedShort.length === 0}
                onClick={() =>
                  askConfirm(
                    '删除极短行程',
                    `确认删除所选 ${selectedShort.length} 条无效行程外壳？（原始 positions 数据保留，仅解除 drive_id 关联）`,
                    async () => {
                      const res = await dataApi.deleteDrives(selectedShort);
                      setNotice(`已清理 ${res.deleted} 条极短行程`);
                      await refreshAll();
                    }
                  )
                }
                class="rounded bg-rose-500 disabled:bg-slate-700 disabled:text-slate-400 text-white px-2.5 py-1 cursor-pointer"
              >
                删除所选 ({selectedShort.length})
              </button>
            </div>
          </div>
          <div class="max-h-56 overflow-y-auto space-y-1 text-xs">
            {report.short_drives.map((d) => (
              <label key={d.id} class="flex items-center justify-between rounded border border-slate-800/70 bg-slate-900/40 px-2.5 py-1.5 cursor-pointer">
                <span class="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={selectedShort.includes(d.id)}
                    onChange={() => toggleShort(d.id)}
                  />
                  <span class="tabular-nums">#{d.id} · {d.start_date}</span>
                  <span class="text-slate-400">{d.start_address || '—'}</span>
                </span>
                <span class="tabular-nums text-slate-400">
                  {(d.distance_km ?? 0).toFixed(2)} km · {d.duration_min ?? 0} min
                </span>
              </label>
            ))}
          </div>
        </div>
      )}

      {/* Advanced: Cross-Car Merge */}
      {cars.length > 1 && (
        <details class="rounded-xl border border-slate-800 bg-[#111622] p-4">
          <summary class="text-sm font-semibold text-white cursor-pointer">
            高级：跨车辆历史数据合并（重复车辆档案归并）
          </summary>
          <div class="mt-3 flex flex-wrap items-end gap-3 text-xs">
            <label class="text-slate-400">
              源车辆（被迁出）
              <select
                value={srcCar}
                onChange={(e) => setSrcCar(Number(e.currentTarget.value))}
                class="mt-1 block rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100"
              >
                {cars.map((c) => (
                  <option key={c.car.id} value={c.car.id}>
                    #{c.car.id} {c.car.name || c.car.vin}
                  </option>
                ))}
              </select>
            </label>
            <label class="text-slate-400">
              目标车辆（保留）
              <select
                value={dstCar}
                onChange={(e) => setDstCar(Number(e.currentTarget.value))}
                class="mt-1 block rounded bg-slate-900 border border-slate-700 px-2 py-1.5 text-slate-100"
              >
                {cars.map((c) => (
                  <option key={c.car.id} value={c.car.id}>
                    #{c.car.id} {c.car.name || c.car.vin}
                  </option>
                ))}
              </select>
            </label>
            <label class="flex items-center gap-1.5 text-slate-300 pb-1.5">
              <input
                type="checkbox"
                checked={deleteSourceCar}
                onChange={(e) => setDeleteSourceCar(e.currentTarget.checked)}
              />
              迁移后删除源车辆档案
            </label>
            <button
              type="button"
              disabled={srcCar === dstCar}
              onClick={() =>
                askConfirm(
                  '跨车辆历史数据迁移',
                  `将车辆 #${srcCar} 的全部行程、充电、轨迹点、状态与更新记录合并到车辆 #${dstCar}？此操作会批量改写 car_id，建议先创建备份。`,
                  async () => {
                    const res = await dataApi.mergeCars(srcCar, dstCar, deleteSourceCar);
                    setNotice(
                      `迁移完成：${res.moved_drives} 行程、${res.moved_charges} 充电、${res.moved_positions} 定位点`
                    );
                    onCarsChanged?.();
                    await refreshAll();
                  },
                  'MERGE'
                )
              }
              class="rounded bg-rose-600 disabled:bg-slate-700 text-white px-3 py-1.5 font-medium cursor-pointer"
            >
              执行跨车辆合并
            </button>
          </div>
        </details>
      )}

      {/* Native Confirm Dialog */}
      <dialog
        ref={dlgRef}
        class="rounded-xl border border-slate-700 bg-[#111622] text-slate-100 p-5 max-w-md w-[90vw] backdrop:bg-black/70 m-auto"
      >
        {pendingAction && (
          <div class="space-y-3">
            <h3 class="text-sm font-semibold text-white">{pendingAction.title}</h3>
            <p class="text-xs text-slate-300 leading-relaxed">{pendingAction.detail}</p>
            {pendingAction.requirePhrase && (
              <input
                type="text"
                value={confirmText}
                onInput={(e) => setConfirmText(e.currentTarget.value)}
                placeholder={`请输入 ${pendingAction.requirePhrase} 确认`}
                class="w-full rounded bg-slate-900 border border-slate-700 px-2.5 py-1.5 text-xs text-white"
              />
            )}
            <div class="flex justify-end gap-2 pt-2 text-xs">
              <button
                type="button"
                onClick={() => {
                  dlgRef.current?.close();
                  setPendingAction(null);
                }}
                class="rounded border border-slate-700 px-3 py-1.5 text-slate-300 hover:bg-slate-800 cursor-pointer"
              >
                取消
              </button>
              <button
                type="button"
                disabled={
                  Boolean(pendingAction.requirePhrase) &&
                  confirmText.trim() !== pendingAction.requirePhrase
                }
                onClick={confirmExecute}
                class="rounded bg-sky-500 disabled:bg-slate-700 text-slate-950 font-medium px-3 py-1.5 cursor-pointer"
              >
                确认执行
              </button>
            </div>
          </div>
        )}
      </dialog>
    </div>
  );
}
