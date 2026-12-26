/* The page: buttons, what they say, and Premiere behind them. */
(function () {
  'use strict';
  var cep = window.__adobe_cep__, $ = function (id) { return document.getElementById(id); };
  var english = {
    take: 'Send to BAE', takeHint: 'The selected clips become a composition in BAE. What you make of them goes above the clips.',
    place: 'To Timeline', placeHint: 'The composition that is open in BAE, at the playhead',
    settings: 'Settings', settingsHint: 'Whether changes in BAE are taken over by themselves',
    refresh: 'Update', refreshHint: 'Looks for changes in BAE now',
    auto: 'Update by itself when something changes in BAE',
    idle: 'Connected', none: 'Connected. Nothing of BAE is in this project yet.',
    'no-bae': 'BAE is not open', 'no-baeHint': 'The clips play as they are. Open BAE to change them.',
    'no-sequence': 'Open a sequence first.', sending: 'Sending', waiting: 'Waiting for BAE', waitingHint: 'It renders when nobody edits.',
    left: 'Not brought over:', rendering: 'Rendering', placed: 'On the timeline', changed: 'Updated', failed: 'Not done',
    'no clips': 'Select clips on the timeline first.', 'no adobe': 'Open this in Premiere: Window > Extensions > BAE.'
  };
  var chinese = {
    take: '送进 BAE', takeHint: '选中的片段在 BAE 里变成一个合成，做好的画面盖在原片段上面',
    place: '放到时间轴', placeHint: '把 BAE 里打开的合成放到播放头的位置',
    settings: '设置', settingsHint: 'BAE 里改了，这里要不要自动换',
    refresh: '更新', refreshHint: '现在就看 BAE 里有没有改动',
    auto: 'BAE 里改了就自动更新',
    idle: '已连接', none: '已连接，这个工程里还没有 BAE 的合成',
    'no-bae': 'BAE 没有打开', 'no-baeHint': '片段照常播放，打开 BAE 才能改。',
    'no-sequence': '请先打开一条序列。', sending: '正在传输', waiting: '等 BAE 渲染', waitingHint: '停手半秒后开始。',
    left: '没有带过来：', rendering: '正在渲染', placed: '已放到时间轴', changed: '已更新', failed: '没有完成',
    'no clips': '请先在时间轴上选中片段。', 'no adobe': '请在 Premiere 的“窗口 > 扩展 > BAE”里打开。'
  };
  var language = 'en';
  try { language = JSON.parse(cep.getHostEnvironment()).appUILocale; } catch (error) { /* a browser */ }
  var words = /^zh/.test(language) ? chinese : english;
  document.documentElement.lang = language.replace('_', '-');

  function label() {
    document.querySelectorAll('[data-text]').forEach(function (button) {
      var name = button.getAttribute('data-text'), span = button.querySelector('span');
      if (span) { span.textContent = words[name]; }
      button.setAttribute('aria-label', words[name]);
      function show() {
        var box = $('tooltip'), at = button.getBoundingClientRect();
        $('tooltip-title').textContent = words[name];
        $('tooltip-hint').textContent = words[name + 'Hint'];
        box.hidden = false;
        box.style.left = Math.max(8, Math.min(at.left, window.innerWidth - box.offsetWidth - 8)) + 'px';
        box.style.top = Math.min(at.bottom + 6, Math.max(8, window.innerHeight - box.offsetHeight - 8)) + 'px';
      }
      function hide() { $('tooltip').hidden = true; }
      button.addEventListener('mouseenter', show);
      button.addEventListener('focus', show);
      ['mouseleave', 'blur', 'click'].forEach(function (e) { button.addEventListener(e, hide); });
    });
    document.querySelectorAll('[data-label]').forEach(function (e) { e.textContent = words[e.getAttribute('data-label')]; });
  }

  var said = 0;
  function status(kind, title, detail, part) {
    $('status').className = 'status ' + kind;
    $('status-icon').textContent = {error: '!', busy: '◌', off: '○'}[kind] || '✓';
    $('status-title').textContent = title;
    $('status-detail').textContent = detail || '';
    $('bar').hidden = part === undefined;
    $('bar').value = part || 0;
  }
  function show(now) {
    var why = {'nothing is selected': words['no clips'], 'no sequence is open': words['no-sequence'], 'no-sequence': words['no-sequence']};
    $('take').disabled = $('place').disabled = $('refresh').disabled = now.state === 'no-bae' || now.state === 'sending';
    if (now.state === 'no-bae' || now.why === 'no-bae') { status('off', words['no-bae'], words['no-baeHint']); return; }
    if (now.state === 'failed') { said = Date.now(); status('error', words.failed, why[now.why] || now.why); return; }
    if (now.state === 'done') { said = Date.now(); 
      // What of the clips did not come along: the first few.
      var left = (now.left || []).slice(0, 5);
      status('', words[now.what], now.name + (left.length ? '\n' + words.left + '\n' + left.join('\n') : ''));
      return;
    }
    if (now.state === 'rendering') { status('busy', words.rendering, now.name, now.total ? now.done / now.total : 0); return; }
    if (now.state === 'sending') { status('busy', words.sending); return; }
    if (now.state === 'waiting') { status('busy', words.waiting, words.waitingHint); return; }
    // What was said last stays for a while.
    if (Date.now() - said > 6000) { status('', now.comps ? words.idle : words.none); }
  }

  label();
  if (!cep) { status('error', words['no adobe']); return; }
  function host(name, argument) {
    return new Promise(function (resolve, reject) {
      cep.evalScript('BAEPremiere.call(' + JSON.stringify(name) + ',' + JSON.stringify(argument || {}) + ')', function (raw) {
        if (raw.indexOf('BAE_ERROR:') === 0) { reject(new Error(raw.slice(10))); return; }
        try { resolve(JSON.parse(raw)); } catch (error) { reject(new Error('Premiere: ' + raw)); }
      });
    });
  }
  function read(file) {
    var got = window.cep.fs.readFile(file);
    return got.err ? null : got.data;
  }
  var bae = new window.BaeLink.Bae(read, cep.getSystemPath('userData'), window.fetch.bind(window));
  var sync = new window.BaeSync(bae, host, show);
  try { $('auto').checked = localStorage.getItem('bae.auto') !== 'false'; } catch (error) { /* not kept */ }
  sync.auto = $('auto').checked;
  $('auto').addEventListener('change', function () {
    sync.auto = this.checked;
    try { localStorage.setItem('bae.auto', String(this.checked)); } catch (error) { /* not kept */ }
  });
  $('take').addEventListener('click', function () { sync.take(); });
  $('place').addEventListener('click', function () { sync.place(); });
  $('refresh').addEventListener('click', function () { said = 0; sync.look(true); });
  $('settings-toggle').addEventListener('click', function () {
    var open = $('settings').hidden;
    $('settings').hidden = !open;
    this.setAttribute('aria-expanded', String(open));
  });
  // The next look begins when the last one is over: a slow Premiere is not asked twice.
  (function next() { sync.look().then(function () { setTimeout(next, 700); }); }());
}());
