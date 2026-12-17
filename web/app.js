const $ = (id) => document.getElementById(id);
let lastRows = [];

function settings() {
  return {
    sync_variant: $('variant').value,
    compare_variant: $('compareVariant').value,
    conflict_policy: $('conflictPolicy').value,
    time_tolerance_secs: parseInt($('timeTolerance').value || '2', 10),
    filter: {
      include: $('include').value.split(/[;\n]/).map(s => s.trim()).filter(Boolean),
      exclude: $('exclude').value.split(/[;\n]/).map(s => s.trim()).filter(Boolean),
    },
    zip: {
      compression: $('zipCompression').value,
      level: null,
      usb_optimize: $('usbOptimize').checked,
      keep_empty_dirs: $('keepEmptyDirs').checked,
      write_zip_backup: $('writeZipBackup').checked,
    },
    versioning: $('versioning').checked,
  };
}

function fmtSize(n) {
  if (n === null || n === undefined) return '';
  if (n < 1024) return n + ' B';
  if (n < 1048576) return (n / 1024).toFixed(1) + ' KB';
  if (n < 1073741824) return (n / 1048576).toFixed(1) + ' MB';
  return (n / 1073741824).toFixed(2) + ' GB';
}
function fmtTime(t) {
  if (!t) return '';
  const d = new Date(t * 1000);
  const p = (x) => String(x).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth()+1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
const CAT_LABEL = { equal:'相同', only_left:'仅左', only_right:'仅右', left_newer:'左较新', right_newer:'右较新', conflict:'冲突', moved_left_to_right:'移动→', moved_right_to_left:'移动←', type_mismatch:'类型不同' };
const ACT_LABEL = { none:'—', copy_l2r:'复制 →ZIP', copy_r2l:'← 解压到本地', delete_left:'删除左侧', delete_right:'从ZIP删除', rename_l2r:'ZIP内重命名(raw copy)', rename_r2l:'本地重命名', conflict:'冲突-人工处理', mk_dir_left:'左侧建目录', mk_dir_right:'ZIP 建目录' };

function renderStats(r) {
  const s = r.summary;
  $('stats').innerHTML =
    `<b>共 ${s.total}</b><b class="ok">相同 ${s.equal}</b><b>仅左 ${s.only_left}</b><b>仅右 ${s.only_right}</b>` +
    `<b class="warn">左较新 ${s.left_newer}</b><b class="warn">右较新 ${s.right_newer}</b>` +
    `<b class="bad">冲突 ${s.conflict}</b><b>移动 ${s.moves}</b>` +
    `<b>索引(${r.index_hits ? '命中缓存' : '重新扫描'})</b><b>${r.elapsed_ms} ms</b>` +
    `<b>${r.drive_hint || ''}</b>`;
}

function renderRows(rows) {
  const tb = $('rows');
  if (!rows.length) { tb.innerHTML = '<tr><td colspan="7" class="hint">无差异 / 无条目</td></tr>'; return; }
  tb.innerHTML = rows.map(r => {
    const cls = r.category === 'equal' ? 'equal' : r.category.startsWith('moved') ? 'moved' : r.category;
    return `<tr class="${cls}">
      <td class="path">${r.path}</td>
      <td>${r.is_dir ? '&lt;DIR&gt;' : fmtSize(r.left_size)}</td>
      <td>${fmtTime(r.left_mtime)}</td>
      <td>${r.is_dir ? '&lt;DIR&gt;' : fmtSize(r.right_size)}</td>
      <td>${fmtTime(r.right_mtime)}</td>
      <td>${ACT_LABEL[r.action] || r.action}</td>
      <td>${r.note || ''}</td></tr>`;
  }).join('');
}

async function loadDrives() {
  try {
    const r = await (await fetch('/api/drives')).json();
    $('driveList').innerHTML = r.map(d => `<option value="${d.root}">${d.letter}: ${d.label} (${d.drive_type}${d.removable ? ', 可移动' : ''}) 空闲 ${fmtSize(d.free_bytes)}</option>`).join('');
  } catch (e) {}
}

async function doCompare() {
  const left = $('left').value.trim(); let right = $('right').value.trim();
  if (!left || !right) { $('stats').textContent = '请先填写左侧文件夹和右侧 zip 路径'; return; }
  right = normRight(right);
  $('stats').textContent = '比较中...';
  const t0 = performance.now();
  const resp = await fetch('/api/compare', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify({ left, right, settings: settings() }) });
  const data = await resp.json();
  if (!resp.ok) { $('stats').textContent = '错误: ' + data.error; return; }
  lastRows = data.rows;
  renderStats(data);
  renderRows(data.rows);
  $('statusbar').textContent = `比较完成: ${data.rows.length} 行, ${(performance.now()-t0).toFixed(0)} ms`;
}

function uiConfirm(msg) {
  return new Promise((resolve) => {
    const dlg = $('confirmDlg');
    if (!dlg || typeof dlg.showModal !== 'function') { resolve(window.confirm(msg)); return; }
    $('confirmMsg').textContent = msg;
    dlg.returnValue = '';
    const onClose = () => { dlg.removeEventListener('close', onClose); resolve(dlg.returnValue === 'ok'); };
    dlg.addEventListener('close', onClose);
    dlg.showModal();
  });
}

function normRight(v) {
  // 右侧必须是 zip 路径；无扩展名时自动补 .zip 并回写到输入框
  let s = v.trim();
  if (!s) return s;
  if (!/\.zip$/i.test(s)) {
    if (/\.\w+$/.test(s) === false) { s = s + '.zip'; }
  }
  if ($('right').value.trim() !== s) $('right').value = s;
  return s;
}

function showBanner(cls, text) {
  const b = $('banner');
  if (!b) return;
  b.className = 'banner ' + cls;
  b.textContent = text;
  b.hidden = false;
}

async function doSync() {
  const left = $('left').value.trim(); let right = $('right').value.trim();
  if (!left || !right) { $('stats').textContent = '请先填写左侧文件夹和右侧 zip 路径'; return; }
  right = normRight(right);
  const msg = '开始同步？\n左侧: ' + left + '\n右侧: ' + right;
  if (!(await uiConfirm(msg))) return;
  $('stats').textContent = '正在同步...';
  showBanner('info', '正在同步… 左侧: ' + left + ' → 右侧: ' + right);
  let resp, data;
  try {
    resp = await fetch('/api/sync', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify({ left, right, settings: settings() }) });
    data = await resp.json();
  } catch (e) {
    $('stats').textContent = '同步错误: ' + e;
    showBanner('err', '同步失败: ' + e);
    return;
  }
  if (!resp.ok) {
    $('stats').textContent = '同步错误: ' + data.error;
    showBanner('err', '同步失败: ' + data.error);
    return;
  }
  const created = data.created_zip ? '（已创建新 ZIP）' : '';
  const line = `同步完成 run#${data.run_id}${created}: 左→ZIP ${data.copied_l2r}, ZIP→左 ${data.copied_r2l}, 删除 ${data.deleted_left}/${data.deleted_right}, 重命名 ${data.renamed}, 版本 ${data.versioned}, 用时 ${data.elapsed_ms} ms → ${data.right_zip || right}`;
  showBanner('ok', line);
  $('statusbar').textContent = line;
  await doCompare();
}

$('btnCompare').onclick = doCompare;
$('btnSync').onclick = doSync;
$('btnSettings').onclick = () => $('settingsDlg').showModal();
$('btnSwap').onclick = () => { const l = $('left').value; $('left').value = $('right').value; $('right').value = l; };
document.addEventListener('keydown', (e) => { if (e.key === 'F5') { e.preventDefault(); doCompare(); } if (e.key === 'F9') { e.preventDefault(); doSync(); } });
loadDrives();
