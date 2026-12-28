import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const outDir = path.resolve(import.meta.dirname, '../web/dist');
const BACKEND_TARGET = process.env.PANEL_BACKEND_URL || 'http://localhost:2053';

const PANEL_API_PREFIXES = ['panel/api/', 'panel/csrf-token', 'api/'];

function readCargoVersion() {
  try {
    const cargoToml = fs.readFileSync(path.resolve(import.meta.dirname, '../Cargo.toml'), 'utf8');
    const match = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
    return match ? match[1] : '';
  } catch {
    return '';
  }
}

// `apply: 'serve'` injects runtime globals during `vite dev`; production
// builds get them injected by `src/web/mod.rs`.
function injectBasePathPlugin() {
  return {
    name: 'lumen-inject-base-path',
    apply: 'serve',
    transformIndexHtml(html) {
      const version = readCargoVersion().replace(/\\/g, '\\\\').replace(/"/g, '\\"');
      const tag = `<script>window.X_UI_BASE_PATH="/";window.X_UI_CUR_VER="${version}";</script>`;
      return html.replace('</head>', `${tag}</head>`);
    },
  };
}

// Cloudflare Rocket Loader breaks ES-module semantics; data-cfasync="false" opts out.
function rocketLoaderOptOutPlugin() {
  return {
    name: 'lumen-rocket-loader-opt-out',
    apply: 'build',
    transformIndexHtml(html) {
      return html.replaceAll('<script ', '<script data-cfasync="false" ');
    },
  };
}

// Pre-compress built JS/CSS assets into `.gz` and drop the uncompressed source
// files. `src/web/mod.rs` serves `.gz` zero-copy when clients accept gzip (all
// modern browsers) and decompresses on the fly otherwise, cutting both embedded
// binary size and wire transfer by ~70%.
function precompressAssetsPlugin() {
  return {
    name: 'lumen-precompress-assets',
    apply: 'build',
    closeBundle() {
      const assetsDir = path.join(outDir, 'assets');
      if (!fs.existsSync(assetsDir)) return;
      for (const entry of fs.readdirSync(assetsDir, { withFileTypes: true })) {
        if (!entry.isFile()) continue;
        if (!entry.name.endsWith('.js') && !entry.name.endsWith('.css')) continue;
        const filePath = path.join(assetsDir, entry.name);
        const raw = fs.readFileSync(filePath);
        if (raw.length < 1024) continue;
        const gz = zlib.gzipSync(raw, { level: 9 });
        if (gz.length < raw.length) {
          fs.writeFileSync(`${filePath}.gz`, gz);
          fs.unlinkSync(filePath);
        }
      }
    },
  };
}

function bypassSpaRoute(req) {
  if (req.method !== 'GET') return undefined;
  const url = req.url.split('?')[0];
  if (url === '/') return '/login.html';

  const stripped = url.replace(/^\/+/, '');
  for (const prefix of PANEL_API_PREFIXES) {
    if (stripped.startsWith(prefix)) return undefined;
  }
  if (stripped === 'panel' || stripped === 'panel/' || stripped.startsWith('panel/')) {
    return '/index.html';
  }
  return undefined;
}

function makeBackendProxy(target) {
  return {
    target,
    changeOrigin: true,
    bypass: bypassSpaRoute,
    configure(proxy) {
      let warned = false;
      proxy.on('error', (err, req) => {
        const codes = new Set();
        if (err && err.code) codes.add(err.code);
        if (err && Array.isArray(err.errors)) {
          for (const inner of err.errors) {
            if (inner && inner.code) codes.add(inner.code);
          }
        }
        const offline = codes.has('ECONNREFUSED') || codes.has('ECONNRESET');
        if (offline) {
          if (!warned) {
            warned = true;
            // eslint-disable-next-line no-console
            console.warn(
              `[proxy] backend ${target} is not reachable — start xray-panel-rs to forward ${req?.url || 'requests'}.`,
            );
          }
          return;
        }
        // eslint-disable-next-line no-console
        console.error('[proxy]', err);
      });
    },
  };
}

export default defineConfig({
  plugins: [
    react(),
    injectBasePathPlugin(),
    rocketLoaderOptOutPlugin(),
    precompressAssetsPlugin(),
  ],
  resolve: {
    alias: {
      '@': path.resolve(import.meta.dirname, 'src'),
    },
  },
  experimental: {
    renderBuiltUrl(filename, { hostType }) {
      if (hostType === 'js') {
        return {
          runtime: `((window.X_UI_BASE_PATH||'/')+${JSON.stringify(filename)})`,
        };
      }
      return undefined;
    },
  },
  build: {
    outDir,
    emptyOutDir: true,
    sourcemap: process.env.XUI_SOURCEMAP === 'true',
    target: 'es2020',
    chunkSizeWarningLimit: 1500,
    rollupOptions: {
      input: {
        index: path.resolve(import.meta.dirname, 'index.html'),
        login: path.resolve(import.meta.dirname, 'login.html'),
      },
      output: {
        manualChunks(id) {
          if (!id.includes('node_modules')) return undefined;
          if (id.includes('/node_modules/antd/')) return 'vendor-antd';
          if (id.includes('/@ant-design/icons/') || id.includes('/@ant-design/icons-svg/')) {
            return 'vendor-icons';
          }
          if (
            id.includes('/node_modules/@rc-component/') ||
            id.includes('/node_modules/rc-') ||
            id.includes('/@ant-design/cssinjs') ||
            id.includes('/@ant-design/colors') ||
            id.includes('/@ant-design/fast-color') ||
            id.includes('/@ant-design/react-slick') ||
            id.includes('/@ctrl/tinycolor')
          ) {
            return 'vendor-antd';
          }
          if (
            id.includes('/node_modules/react-i18next/') ||
            id.includes('/node_modules/i18next/')
          ) {
            return 'vendor-i18next';
          }
          if (
            id.includes('/node_modules/react/') ||
            id.includes('/node_modules/react-dom/') ||
            id.includes('/node_modules/scheduler/')
          ) {
            return 'vendor-react';
          }
          if (
            id.includes('/node_modules/codemirror/') ||
            id.includes('/node_modules/@codemirror/') ||
            id.includes('/node_modules/@lezer/')
          ) {
            return 'vendor-codemirror';
          }
          if (id.includes('/node_modules/persian-calendar-suite/')) return 'vendor-jalali';
          if (id.includes('/node_modules/otpauth/')) return 'vendor-otpauth';
          if (id.includes('/node_modules/@tanstack/')) return 'vendor-tanstack';
          if (id.includes('/node_modules/react-router')) return 'vendor-router';
          if (id.includes('/node_modules/uplot/')) return 'vendor-uplot';
          if (id.includes('dayjs')) return 'vendor-dayjs';
          return 'vendor';
        },
      },
    },
  },
  server: {
    port: 5173,
    strictPort: true,
    proxy: {
      '^/(?:[^/]+/)?(login|logout|getTwoFactorEnable|csrf-token|panel|api|server)(?:/|$)':
        makeBackendProxy(BACKEND_TARGET),
      '^/$': makeBackendProxy(BACKEND_TARGET),
      '^/(?:[^/]+/)?ws$': {
        target: BACKEND_TARGET.replace(/^http/, 'ws'),
        ws: true,
        changeOrigin: true,
      },
    },
  },
});
