// Renders the desktop app frontend (crates/ferrite-server/ui) with demo data in headless
// Chromium and writes the README screenshots to docs/assets/ui. No server is started.
//
//   node tools/ui_screenshots.js
const fs = require('fs');
const path = require('path');
const { chromium } = require('playwright');

const ROOT = path.resolve(__dirname, '..');
const UI = 'file://' + path.join(ROOT, 'crates/ferrite-server/ui/index.html');
const OUT = path.join(ROOT, 'docs/assets/ui');
const VERSION = fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8').match(/^version = "([^"]+)"/m)[1];

// Runs in the page before the app scripts: a stand-in for the Tauri IPC bridge.
function mock(version) {
  const handlers = {};
  const emit = (name, payload) => (handlers[name] || []).forEach((h) => h({ payload }));
  const inventory = [
    [0, 'minecraft:diamond_sword', 1], [1, 'minecraft:iron_pickaxe', 1], [2, 'minecraft:torch', 48],
    [3, 'minecraft:bread', 16], [4, 'minecraft:oak_planks', 64], [9, 'minecraft:cobblestone', 64],
    [10, 'minecraft:iron_ingot', 23], [13, 'minecraft:arrow', 32], [36, 'minecraft:iron_boots', 1],
    [38, 'minecraft:iron_chestplate', 1], [40, 'minecraft:shield', 1],
  ].map(([slot, item, count]) => ({ slot, item, count }));
  const player = (name, dimension, pos, health, gamemode, xpLevel) =>
    ({ name, dimension, pos, health, maxHealth: 20, food: 17, gamemode, xpLevel, inventory });
  const plugin = (name, ver, runtime, status, description, hue) => ({
    name, version: ver, runtime, status, description, hue, file: `${name}.jar`, icon: name[0], enabled: true,
  });
  const answers = {
    server_info: {
      address: '0.0.0.0:25565', version, protocol: 777, storage: 'fworld', compression: 'auto', threads: 0,
      availableThreads: 12, compressionThreshold: 256, compressionLevel: 6, skipIncompressible: true,
      writerOffloadBytes: 4096, batchLingerMs: 2, maxConnections: 4096, lightingPool: false,
    },
    read_config_values: {
      motd: 'A Ferrite server', 'max-players': 200, 'view-distance': 10, difficulty: 2, gamemode: 'survival',
      'online-mode': true, whitelist: false, generator: 'rust', world: 'world', 'backup-interval-mins': 60,
    },
    read_config_file: [
      '# ferrite.toml', 'bind-address = "0.0.0.0:25565"', 'online-mode = true', 'motd = "A Ferrite server"',
      'max-players = 200', 'view-distance = 10', 'storage = "fworld"', 'compression = "auto"',
      'generator = "rust"', 'threads = 0', 'lighting-pool = false', '', '[network]',
      'send-queue-bytes = 2097152', 'writer-offload-bytes = 4096', '', '[plugins]', 'enabled = true',
    ].join('\n'),
    plugins_snapshot: {
      dir: 'plugins', enabled: true, hostRunning: true,
      plugins: [
        plugin('EssentialsX', '2.22.0', 'jvm', 'running', 'Homes, warps, kits and chat commands.', 12),
        plugin('LuckPerms', '5.5.0', 'jvm', 'running', 'Permissions and groups.', 140),
        plugin('RegionGuard', '1.4.2', 'native', 'native', 'Region protection, converted to Rust.', 210),
        plugin('ChestShops', '3.1.0', 'jvm', 'disabled', 'Player chest shops.', 280),
      ],
    },
    dashboard_snapshot: { running: true, uptimeSecs: 4823 },
    item_catalog: [],
  };
  window.__TAURI__ = {
    core: { invoke: async (cmd) => answers[cmd] ?? null },
    event: { listen: async (name, handler) => { (handlers[name] ||= []).push(handler); return () => {}; } },
    window: { getCurrentWindow: () => undefined },
  };

  let tick = 0;
  const dashboard = () => {
    tick += 1;
    const wave = (a, b, p) => a + b * Math.sin(tick / p);
    return {
      running: true, tps5s: 20, tps1m: 20, tps5m: 19.98, msptAvg: wave(3.4, 0.5, 5), msptP50: 3.1,
      msptP95: wave(5.6, 0.7, 4), msptP99: wave(7.2, 1.1, 3), msptMax: 14.8, connections: 100,
      bytesIn: tick * 190000, bytesOut: tick * 2400000, chunksGenerated: 1200 + tick * 40,
      chunkGenTotalMs: (1200 + tick * 40) * 5.8, chunkGenLastMs: wave(5.6, 1.4, 6), chunkGenMaxMs: 21.9,
      rssMb: 575, cpuPct: 38.4, threads: 12, uptimeSecs: 4823 + tick, accepted: 214, dropped: 0,
      pregen: { running: true, done: 2816, total: 4096, chunksPerSec: 940, percent: 68.7, etaSecs: 2 },
      stageRows: [
        ['entity.tick', 61.2], ['chunk.send', 44.7], ['tracker.update', 31.9], ['block.ticks', 17.4],
        ['fluid.ticks', 9.8], ['redstone', 6.1], ['player.tick', 4.9], ['spawning', 3.3],
      ].map(([name, selfMs]) => ({ name, selfMs, calls: 1200 })),
    };
  };
  window.__demo = () => {
    emit('server-started');
    emit('server-log', [
      `[12:41:02 INFO]: Starting Ferrite ${version} for Minecraft Java 26.3 (protocol 777)`,
      '[12:41:02 INFO]: Loading vanilla data from vanilla/26.3/generated',
      '[12:41:02 INFO]: Storage: .fworld v4 (zstd), 12 worker threads',
      '[12:41:03 INFO]: Nether and End dimension sources ready',
      '[12:41:03 INFO]: Plugin host: JVM bridge started, native loader ready',
      '[12:41:03 INFO]: Done (1.0s)! Listening on 0.0.0.0:25565',
      '[12:41:07 INFO]: Steve joined the game',
      '[12:41:07 INFO]: Alex joined the game',
      '[12:41:11 INFO]: Alex issued server command: /tps',
      '[12:41:11 INFO]: TPS from last 1m, 5m, 15m: 20.0, 20.0, 20.0',
      '[12:41:15 INFO]: Region tick: 4 regions active, 100 players, p99 7.2 ms',
      "[12:41:22 WARN]: Can't keep up! Running 38 ms behind, skipping 0 tick(s)",
      '[12:41:29 INFO]: Worldgen: 1,204 chunks generated, 5.8 ms/chunk average',
      '[12:41:33 INFO]: Player Steve moved to world minecraft:the_nether',
    ].join('\n'));
    emit('server-metrics', { tps: 20, mspt: 3.4 });
    emit('server-players', [
      player('Steve', 'the_nether', [12.5, 68, -40.2], 18, 0, 12),
      player('Alex', 'overworld', [-310.4, 71, 95.7], 20, 1, 30),
      player('Builder01', 'overworld', [44, 64, 8], 14, 0, 4),
    ]);
    for (let i = 0; i < 90; i += 1) emit('server-dashboard', dashboard());
  };
}

// [file name, theme, view]
const SHOTS = [
  ['console', 'dark'], ['dashboard', 'dark'], ['settings', 'dark'], ['config', 'dark'],
  ['plugins', 'dark'], ['players', 'dark'], ['world', 'dark'], ['console', 'light'],
];

(async () => {
  const browser = await chromium.launch();
  for (const [view, theme] of SHOTS) {
    const page = await browser.newPage({ viewport: { width: 1440, height: 960 }, deviceScaleFactor: 1.5 });
    page.on('pageerror', (e) => console.log(view, e.message));
    await page.addInitScript(mock, VERSION);
    await page.addInitScript((t) => {
      localStorage.setItem('ferrite.ui.theme', t);
      localStorage.setItem('ferrite-ui-lang', 'ko');
    }, theme);
    await page.goto(UI);
    await page.evaluate(() => window.__demo());
    if (view !== 'console') await page.locator(`#navDock [data-view="${view}"]`).click();
    await page.evaluate(() => window.__demo());
    await page.waitForTimeout(1200);
    await page.screenshot({ path: path.join(OUT, `ui-${view}-${theme}.png`) });
    await page.close();
  }
  await browser.close();
})();
