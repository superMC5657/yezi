import React from 'react';
import ReactDOM from 'react-dom/client';
import { chooseStartupLanguage, initializeI18n } from './i18n';
import './styles/fluent.css';
import { initZLog } from './lib/z-log';
import { appZoomFactor, fontScaleFor } from './utils/density';
import { ErrorBoundary } from './components/ErrorBoundary';

void initZLog();

// Rust 壳为窗口垫了系统材质时注入该值，样式据此让侧栏透出材质（见 base.css）
const windowMaterial = (window as { __YEZI_WINDOW_MATERIAL__?: string }).__YEZI_WINDOW_MATERIAL__;
if (windowMaterial) document.documentElement.dataset.windowMaterial = windowMaterial;

async function bootstrap(): Promise<void> {
  // Live-demo 入口：在加载 services/api 前安装 Tauri mock 以跳过桌面端门禁；常规构建由 tree-shaking 剔除。
  if (import.meta.env.VITE_DEMO) {
    const { installDemoMock, resolveDemoDisplayDefaults } = await import('./demo/tauri-mock');
    installDemoMock();
    // 预先应用 Demo 显示密度（URL 参数优先级最高），确保首帧渲染一致。
    try {
      const display = resolveDemoDisplayDefaults();
      const demoFactor = appZoomFactor(display.ui_scale);
      if (demoFactor !== null) {
        document.documentElement.style.setProperty('--app-zoom', `${demoFactor}`);
      }
      document.documentElement.setAttribute('data-font-size', display.font_size);
      document.documentElement.style.setProperty('--font-scale', fontScaleFor(display.font_size));
      if (display.theme) {
        const effective = display.theme === 'system'
          ? (window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')
          : display.theme;
        document.documentElement.setAttribute('data-theme', effective);
      }
    } catch {
      // 预先应用属于尽力而为（best-effort）；App 后续会通过 get_settings 应用相同数值
    }
  }

  const [{ initBrowserLockdown }, { isTauri, tauriApi }] = await Promise.all([
    import('./utils/browserLockdown'),
    import('./services/api'),
  ]);
  initBrowserLockdown((url) => tauriApi.openUrl(url));

  // YeZi 仅以 Tauri 桌面端形态运行；浏览器直接打开时给出明确提示，不做模拟降级
  if (!isTauri && !import.meta.env.VITE_DEMO) {
    ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
      <div
        style={{
          minHeight: '100vh',
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          justifyContent: 'center',
          gap: '12px',
          background: 'var(--bg-canvas, #141414)',
          color: 'var(--text-primary, #ffffff)',
        }}
      >
        <h1 style={{ fontSize: 'var(--font-xl)', margin: 0 }}>YeZi 需要在桌面端运行</h1>
        <p style={{ opacity: 0.7, margin: 0 }}>
          当前浏览器环境无法访问系统 API，请通过 Tauri 桌面应用启动（pnpm tauri dev）。
        </p>
      </div>
    );
  } else {
    // One local IPC; locale still has its own deadline and cannot block the App indefinitely.
    const startupSnapshot = tauriApi.getStartupSnapshot();
    const settings = startupSnapshot.then(snapshot => snapshot.settings ?? {});
    // 提前读取已保存的侧栏宽度，赶在首帧之前就绪；不阻塞渲染，读取失败时用默认宽度
    void import('./services/sidebarWidth').then(({ hydrateSidebarWidth }) => hydrateSidebarWidth()).catch(() => {});
    const localeReady = chooseStartupLanguage(settings).then(language => initializeI18n(language));
    const [{ App }] = await Promise.all([import('./App'), localeReady]);
    ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
      <React.StrictMode>
        <ErrorBoundary>
          <App startupSnapshot={startupSnapshot} />
        </ErrorBoundary>
      </React.StrictMode>
    );
  }
}

void bootstrap();
