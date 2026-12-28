import { useCallback, useMemo, useState } from 'react';
import type { ComponentType, CSSProperties } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { useTranslation } from 'react-i18next';
import { Drawer, Layout, Menu, Popover, Space, Tooltip } from 'antd';
import type { MenuProps } from 'antd';
import {
  CloseOutlined,
  ClusterOutlined,
  CodeOutlined,
  DatabaseOutlined,
  DesktopOutlined,
  ExperimentOutlined,
  LogoutOutlined,
  MenuFoldOutlined,
  MenuOutlined,
  MenuUnfoldOutlined,
  MoonFilled,
  MoonOutlined,
  SafetyOutlined,
  SearchOutlined,
  SettingOutlined,
  SunOutlined,
  TranslationOutlined,
} from '@ant-design/icons';

import { HttpUtil, LanguageManager } from '@/utils';
import { pauseAnimationsUntilLeave, useTheme } from '@/hooks/useTheme';
import { PANEL_ROUTES } from '@/routes/panelRoutes';
import './AppSidebar.css';

const LOGOUT_KEY = '__logout__';
const COLLAPSED_WIDTH = 68;
const EXPANDED_WIDTH = 240;
const SIDEBAR_COLLAPSED_KEY = 'lumen-sidebar-collapsed';

function BrandLogo() {
  return (
    <svg
      className="brand-logo-svg"
      width="24"
      height="24"
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
    >
      <rect width="24" height="24" rx="7" fill="currentColor" fillOpacity="0.14" />
      <path
        d="M12 4.5L18.5 8.25V15.75L12 19.5L5.5 15.75V8.25L12 4.5Z"
        stroke="currentColor"
        strokeWidth="1.75"
        strokeLinejoin="round"
      />
      <circle cx="12" cy="12" r="2.25" fill="currentColor" />
    </svg>
  );
}

function readSidebarCollapsed(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === 'true';
  } catch {
    return false;
  }
}

function saveSidebarCollapsed(collapsed: boolean) {
  try {
    localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(collapsed));
  } catch {}
}

interface AppSidebarProps {
  onOpenCommandPalette?: () => void;
}

export default function AppSidebar({ onOpenCommandPalette }: AppSidebarProps) {
  const { t } = useTranslation();
  const { themeMode, isDark, cycleThemeMode } = useTheme();
  const navigate = useNavigate();
  const { pathname, hash } = useLocation();

  const [collapsed, setCollapsed] = useState(readSidebarCollapsed);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [lang, setLang] = useState<string>(() => LanguageManager.getLanguage());
  const [langOpen, setLangOpen] = useState(false);

  const railStyle = useMemo(
    () =>
      ({ '--sider-rail': `${collapsed ? COLLAPSED_WIDTH : EXPANDED_WIDTH}px` }) as CSSProperties,
    [collapsed],
  );

  const toggleCollapsed = useCallback(() => {
    setCollapsed((prev) => {
      const next = !prev;
      saveSidebarCollapsed(next);
      return next;
    });
  }, []);

  const currentTheme: 'light' | 'dark' = isDark ? 'dark' : 'light';
  const panelVersion = window.X_UI_CUR_VER ? `v${window.X_UI_CUR_VER.replace(/^v/i, '')}` : '';

  const themeIcon =
    themeMode === 'system' ? (
      <DesktopOutlined aria-hidden />
    ) : themeMode === 'light' ? (
      <SunOutlined aria-hidden />
    ) : themeMode === 'dark' ? (
      <MoonOutlined aria-hidden />
    ) : (
      <MoonFilled aria-hidden />
    );

  const themeModeLabel =
    themeMode === 'system'
      ? 'Auto'
      : themeMode === 'light'
        ? 'Light'
        : themeMode === 'dark'
          ? 'Dark'
          : 'OLED';

  const supportedLangs = LanguageManager.supportedLanguages as {
    value: string;
    name: string;
    icon: string;
  }[];

  const currentLangShort = useMemo(() => {
    const found = supportedLangs.find((l) => l.value === lang);
    return found ? found.name : lang;
  }, [lang, supportedLangs]);

  const langMenuItems = useMemo(
    () =>
      supportedLangs.map((l) => ({
        key: l.value,
        label: (
          <Space size={8}>
            <span aria-hidden="true">{l.icon}</span>
            <span>{l.name}</span>
          </Space>
        ),
      })),
    [supportedLangs],
  );

  const onLangChange = useCallback((next: string) => {
    setLang(next);
    setLangOpen(false);
    LanguageManager.setLanguage(next);
  }, []);

  const tabs = useMemo<{ key: string; icon: ComponentType; title: string }[]>(
    () => [
      ...PANEL_ROUTES.map((route) => ({
        key: route.path,
        icon: route.icon,
        title: t(route.titleKey),
      })),
      { key: LOGOUT_KEY, icon: LogoutOutlined, title: t('logout') },
    ],
    [t],
  );

  const navItems = useMemo(() => tabs.filter((tab) => tab.key !== LOGOUT_KEY), [tabs]);
  const utilItems = useMemo(() => tabs.filter((tab) => tab.key === LOGOUT_KEY), [tabs]);

  const settingsChildren = useMemo<NonNullable<MenuProps['items']>>(
    () => [
      {
        key: '/settings#general',
        icon: <SettingOutlined aria-hidden />,
        label: t('pages.settings.panelSettings'),
      },
      {
        key: '/settings#security',
        icon: <SafetyOutlined aria-hidden />,
        label: t('pages.settings.securitySettings'),
      },
      {
        key: '/settings#advanced',
        icon: <ExperimentOutlined aria-hidden />,
        label: t('pages.settings.advancedSettings'),
      },
    ],
    [t],
  );

  const xrayChildren = useMemo<NonNullable<MenuProps['items']>>(
    () => [
      {
        key: '/xray#basic',
        icon: <SettingOutlined aria-hidden />,
        label: t('pages.xray.basicTemplate'),
      },
      {
        key: '/xray#balancer',
        icon: <ClusterOutlined aria-hidden />,
        label: t('pages.xray.Balancers'),
      },
      { key: '/xray#dns', icon: <DatabaseOutlined aria-hidden />, label: 'DNS' },
      {
        key: '/xray#advanced',
        icon: <CodeOutlined aria-hidden />,
        label: t('pages.xray.advancedTemplate'),
      },
    ],
    [t],
  );

  const settingsActive = pathname === '/settings';
  const xrayActive = pathname === '/xray';
  const selectedKey = settingsActive
    ? `/settings${hash || '#general'}`
    : xrayActive
      ? `/xray${hash || '#basic'}`
      : pathname === ''
        ? '/'
        : pathname;

  const openSubmenu = settingsActive ? '/settings' : xrayActive ? '/xray' : null;
  const [openKeys, setOpenKeys] = useState<string[]>(() => (openSubmenu ? [openSubmenu] : []));
  if (openSubmenu && !openKeys.includes(openSubmenu)) {
    setOpenKeys([...openKeys, openSubmenu]);
  }

  const toMenuItems = useCallback(
    (items: typeof tabs): MenuProps['items'] =>
      items.map((tab) => {
        const Icon = tab.icon;
        if (tab.key === '/settings') {
          return {
            key: tab.key,
            icon: <Icon aria-hidden />,
            label: tab.title,
            children: settingsChildren,
          };
        }
        if (tab.key === '/xray') {
          return {
            key: tab.key,
            icon: <Icon aria-hidden />,
            label: tab.title,
            children: xrayChildren,
          };
        }
        return { key: tab.key, icon: <Icon aria-hidden />, label: tab.title, title: '' };
      }),
    [settingsChildren, xrayChildren],
  );

  const openLink = useCallback(
    async (key: string) => {
      if (key === LOGOUT_KEY) {
        await HttpUtil.post('/logout');
        window.location.href = window.X_UI_BASE_PATH || '/';
        return;
      }
      navigate(key);
    },
    [navigate],
  );

  const onMenuClick = useCallback<NonNullable<MenuProps['onClick']>>(
    ({ key }) => {
      openLink(String(key));
    },
    [openLink],
  );

  const cycleTheme = useCallback(
    (id: string) => {
      pauseAnimationsUntilLeave(id);
      cycleThemeMode();
    },
    [cycleThemeMode],
  );

  return (
    <div className={`ant-sidebar${collapsed ? ' sidebar-collapsed' : ''}`} style={railStyle}>
      <Layout.Sider
        theme={currentTheme}
        width={EXPANDED_WIDTH}
        collapsedWidth={COLLAPSED_WIDTH}
        collapsed={collapsed}
      >
        <div className="sider-brand">
          <button
            type="button"
            className="brand-home-btn"
            onClick={() => navigate('/')}
            aria-label="Lumen"
          >
            <BrandLogo />
            {!collapsed && (
              <span className="brand-meta">
                <span className="brand-text">Lumen</span>
                {panelVersion && <span className="brand-version">{panelVersion}</span>}
              </span>
            )}
          </button>

          {!collapsed && (
            <Tooltip title={t('menu.pinSidebar')} placement="right">
              <button
                type="button"
                className="sidebar-icon-btn"
                aria-label={t('menu.pinSidebar')}
                aria-expanded={!collapsed}
                onClick={toggleCollapsed}
              >
                <MenuFoldOutlined aria-hidden />
              </button>
            </Tooltip>
          )}
        </div>

        {collapsed && (
          <div className="sider-expand-row">
            <Tooltip title={t('menu.openMenu')} placement="right">
              <button
                type="button"
                className="sidebar-icon-btn"
                aria-label={t('menu.openMenu')}
                aria-expanded={false}
                onClick={toggleCollapsed}
              >
                <MenuUnfoldOutlined aria-hidden />
              </button>
            </Tooltip>
          </div>
        )}

        {onOpenCommandPalette && (
          <div className="sider-cmd-wrap">
            <Tooltip title={`${t('search')} (Ctrl+K)`} placement="right">
              <button
                type="button"
                className="sider-cmd-btn"
                aria-label={t('search')}
                onClick={onOpenCommandPalette}
              >
                <SearchOutlined aria-hidden />
                {!collapsed && (
                  <>
                    <span className="sider-cmd-text">{t('search')}</span>
                    <kbd className="sider-cmd-kbd">Ctrl K</kbd>
                  </>
                )}
              </button>
            </Tooltip>
          </div>
        )}

        <Menu
          theme={currentTheme}
          mode="inline"
          selectedKeys={[selectedKey]}
          openKeys={collapsed ? undefined : openKeys}
          onOpenChange={(keys) => setOpenKeys(keys as string[])}
          className="sider-nav"
          items={toMenuItems(navItems)}
          onClick={onMenuClick}
        />

        <div className="sider-bottom">
          <Tooltip title={`${t('menu.theme')} · ${themeModeLabel}`} placement="right">
            <button
              id="theme-cycle"
              type="button"
              className="sider-theme-btn"
              aria-label={t('menu.theme')}
              onClick={() => cycleTheme('theme-cycle')}
            >
              <span className="sider-theme-icon">{themeIcon}</span>
              {!collapsed && (
                <>
                  <span className="sider-theme-label">{t('menu.theme')}</span>
                  <span className="sider-theme-pill">{themeModeLabel}</span>
                </>
              )}
            </button>
          </Tooltip>

          <Popover
            open={langOpen}
            onOpenChange={setLangOpen}
            placement="rightBottom"
            trigger="click"
            styles={{ content: { padding: 4 } }}
            content={
              <Menu
                mode="vertical"
                selectable
                selectedKeys={[lang]}
                items={langMenuItems}
                onClick={({ key }) => onLangChange(key)}
                style={{ border: 'none', minWidth: 150 }}
              />
            }
          >
            <Tooltip title={t('pages.settings.language')} placement="right">
              <button
                type="button"
                className="sider-theme-btn"
                aria-label={t('pages.settings.language')}
              >
                <span className="sider-theme-icon">
                  <TranslationOutlined aria-hidden />
                </span>
                {!collapsed && (
                  <>
                    <span className="sider-theme-label">{t('pages.settings.language')}</span>
                    <span className="sider-theme-pill">{currentLangShort}</span>
                  </>
                )}
              </button>
            </Tooltip>
          </Popover>

          <Menu
            theme={currentTheme}
            mode="inline"
            selectedKeys={[selectedKey]}
            className="sider-utility"
            items={toMenuItems(utilItems)}
            onClick={onMenuClick}
          />
        </div>
      </Layout.Sider>

      <header className="mobile-topbar">
        <button
          className="mobile-topbar-btn"
          type="button"
          aria-label={t('menu.openMenu')}
          onClick={() => setDrawerOpen(true)}
        >
          <MenuOutlined aria-hidden />
        </button>

        <button type="button" className="mobile-topbar-brand" onClick={() => navigate('/')}>
          <BrandLogo />
          <span className="brand-text">Lumen</span>
        </button>

        <div className="mobile-topbar-actions">
          {onOpenCommandPalette && (
            <button
              className="mobile-topbar-btn"
              type="button"
              aria-label={t('search')}
              onClick={onOpenCommandPalette}
            >
              <SearchOutlined aria-hidden />
            </button>
          )}
          <button
            id="theme-cycle-mobile"
            className="mobile-topbar-btn"
            type="button"
            aria-label={t('menu.theme')}
            title={`${t('menu.theme')} · ${themeModeLabel}`}
            onClick={() => cycleTheme('theme-cycle-mobile')}
          >
            {themeIcon}
          </button>
        </div>
      </header>

      <Drawer
        placement="left"
        closable={false}
        open={drawerOpen}
        rootClassName={currentTheme}
        size="min(82vw, 300px)"
        styles={{
          wrapper: { padding: 0 },
          body: { padding: 0, display: 'flex', flexDirection: 'column', height: '100%' },
          header: { display: 'none' },
        }}
        onClose={() => setDrawerOpen(false)}
      >
        <div className="drawer-header">
          <div className="brand-block">
            <BrandLogo />
            <span className="brand-meta">
              <span className="drawer-brand">Lumen</span>
              {panelVersion && <span className="brand-version">{panelVersion}</span>}
            </span>
          </div>
          <div className="drawer-header-actions">
            <button
              id="theme-cycle-drawer"
              type="button"
              className="sidebar-icon-btn"
              aria-label={t('menu.theme')}
              title={`${t('menu.theme')} · ${themeModeLabel}`}
              onClick={() => cycleTheme('theme-cycle-drawer')}
            >
              {themeIcon}
            </button>
            <button
              className="sidebar-icon-btn"
              type="button"
              aria-label={t('close')}
              onClick={() => setDrawerOpen(false)}
            >
              <CloseOutlined aria-hidden />
            </button>
          </div>
        </div>
        <Menu
          theme={currentTheme}
          mode="inline"
          selectedKeys={[selectedKey]}
          openKeys={openKeys}
          onOpenChange={(keys) => setOpenKeys(keys as string[])}
          className="drawer-menu drawer-nav"
          items={toMenuItems(navItems)}
          onClick={(info) => {
            onMenuClick(info);
            setDrawerOpen(false);
          }}
        />
        <Menu
          theme={currentTheme}
          mode="inline"
          selectedKeys={[selectedKey]}
          className="drawer-menu drawer-utility"
          items={toMenuItems(utilItems)}
          onClick={(info) => {
            onMenuClick(info);
            setDrawerOpen(false);
          }}
        />
      </Drawer>
    </div>
  );
}
