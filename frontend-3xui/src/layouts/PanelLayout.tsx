import { Suspense, lazy, useEffect, useState } from 'react';
import { Outlet } from 'react-router';
import { ConfigProvider, Layout } from 'antd';

import { useWebSocketBridge } from '@/api/websocketBridge';
import { usePageTitle } from '@/hooks/usePageTitle';
import { useTheme } from '@/hooks/useTheme';
import AppSidebar from '@/layouts/AppSidebar';

const CommandPalette = lazy(() => import('@/components/CommandPalette'));

export default function PanelLayout() {
  useWebSocketBridge();
  usePageTitle();
  const { antdThemeConfig } = useTheme();
  const [paletteOpen, setPaletteOpen] = useState(false);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setPaletteOpen((prev) => !prev);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  return (
    <ConfigProvider theme={antdThemeConfig}>
      <Layout className="panel-shell">
        <AppSidebar onOpenCommandPalette={() => setPaletteOpen(true)} />
        <Layout className="panel-main">
          <Outlet />
        </Layout>
      </Layout>
      {paletteOpen && (
        <Suspense fallback={null}>
          <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} />
        </Suspense>
      )}
    </ConfigProvider>
  );
}
