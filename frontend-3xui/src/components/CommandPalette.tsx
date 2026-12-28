import { useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useNavigate } from 'react-router';
import { useTranslation } from 'react-i18next';
import { Modal } from 'antd';
import {
  ClusterOutlined,
  CodeOutlined,
  DatabaseOutlined,
  DesktopOutlined,
  ExperimentOutlined,
  LogoutOutlined,
  MoonFilled,
  MoonOutlined,
  ReloadOutlined,
  SafetyOutlined,
  SearchOutlined,
  SettingOutlined,
  SunOutlined,
} from '@ant-design/icons';

import { PANEL_ROUTES } from '@/routes/panelRoutes';
import { useTheme, type ThemeMode } from '@/hooks/useTheme';
import { HttpUtil } from '@/utils';
import './CommandPalette.css';

interface CommandItem {
  id: string;
  group: string;
  label: string;
  keywords: string;
  icon: ReactNode;
  run: () => void | Promise<void>;
}

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
}

export default function CommandPalette({ open, onClose }: CommandPaletteProps) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { setThemeMode } = useTheme();
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    const timer = window.setTimeout(() => inputRef.current?.focus(), 20);
    return () => window.clearTimeout(timer);
  }, [open]);

  const items = useMemo<CommandItem[]>(() => {
    const navGroup = t('menu.dashboard') === 'Overview' ? 'Navigation' : '页面导航';
    const actionGroup = t('menu.dashboard') === 'Overview' ? 'Quick Actions' : '快捷操作';
    const themeGroup = t('menu.theme');

    const go = (path: string) => {
      onClose();
      navigate(path);
    };

    const setMode = (mode: ThemeMode) => {
      setThemeMode(mode);
      onClose();
    };

    const routeItems: CommandItem[] = PANEL_ROUTES.map((route) => {
      const Icon = route.icon;
      const title = t(route.titleKey);
      return {
        id: `route:${route.path}`,
        group: navGroup,
        label: title,
        keywords: `${title} ${route.path}`,
        icon: <Icon aria-hidden />,
        run: () => go(route.path),
      };
    });

    const subRouteItems: CommandItem[] = [
      {
        id: 'route:/settings#security',
        group: navGroup,
        label: `${t('menu.settings')} · ${t('pages.settings.securitySettings')}`,
        keywords: 'security 2fa password totp 安全 密码 两步验证',
        icon: <SafetyOutlined aria-hidden />,
        run: () => go('/settings#security'),
      },
      {
        id: 'route:/settings#advanced',
        group: navGroup,
        label: `${t('menu.settings')} · ${t('pages.settings.advancedSettings')}`,
        keywords: 'advanced settings 高级 设置',
        icon: <ExperimentOutlined aria-hidden />,
        run: () => go('/settings#advanced'),
      },
      {
        id: 'route:/xray#balancer',
        group: navGroup,
        label: `${t('menu.xray')} · ${t('pages.xray.Balancers')}`,
        keywords: 'balancer 负载均衡',
        icon: <ClusterOutlined aria-hidden />,
        run: () => go('/xray#balancer'),
      },
      {
        id: 'route:/xray#dns',
        group: navGroup,
        label: `${t('menu.xray')} · DNS`,
        keywords: 'dns 域名解析',
        icon: <DatabaseOutlined aria-hidden />,
        run: () => go('/xray#dns'),
      },
      {
        id: 'route:/xray#advanced',
        group: navGroup,
        label: `${t('menu.xray')} · ${t('pages.xray.advancedTemplate')}`,
        keywords: 'json template advanced 高级模板',
        icon: <CodeOutlined aria-hidden />,
        run: () => go('/xray#advanced'),
      },
      {
        id: 'route:/settings#general',
        group: navGroup,
        label: `${t('menu.settings')} · ${t('pages.settings.panelSettings')}`,
        keywords: 'panel update backup 面板 更新 备份',
        icon: <SettingOutlined aria-hidden />,
        run: () => go('/settings#general'),
      },
    ];

    const themeItems: CommandItem[] = [
      {
        id: 'theme:system',
        group: themeGroup,
        label: `${t('menu.theme')} · Auto / System`,
        keywords: 'theme system auto 跟随系统 自动 主题',
        icon: <DesktopOutlined aria-hidden />,
        run: () => setMode('system'),
      },
      {
        id: 'theme:light',
        group: themeGroup,
        label: `${t('menu.theme')} · Light`,
        keywords: 'theme light 浅色 白天 主题',
        icon: <SunOutlined aria-hidden />,
        run: () => setMode('light'),
      },
      {
        id: 'theme:dark',
        group: themeGroup,
        label: `${t('menu.theme')} · Dark`,
        keywords: 'theme dark 深色 暗黑 主题',
        icon: <MoonOutlined aria-hidden />,
        run: () => setMode('dark'),
      },
      {
        id: 'theme:ultra',
        group: themeGroup,
        label: `${t('menu.theme')} · OLED`,
        keywords: 'theme oled ultra-dark 纯黑 主题',
        icon: <MoonFilled aria-hidden />,
        run: () => setMode('ultra'),
      },
    ];

    const actionItems: CommandItem[] = [
      {
        id: 'action:restart-xray',
        group: actionGroup,
        label: t('pages.index.restartXray'),
        keywords: 'restart xray 重启',
        icon: <ReloadOutlined aria-hidden />,
        run: async () => {
          onClose();
          await HttpUtil.post('/panel/api/server/restartXrayService');
        },
      },
      {
        id: 'action:logout',
        group: actionGroup,
        label: t('logout'),
        keywords: 'logout sign out 退出 登录',
        icon: <LogoutOutlined aria-hidden />,
        run: async () => {
          onClose();
          await HttpUtil.post('/logout');
          window.location.href = window.X_UI_BASE_PATH || '/';
        },
      },
    ];

    return [...routeItems, ...subRouteItems, ...actionItems, ...themeItems];
  }, [navigate, onClose, setThemeMode, t]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return items;
    return items.filter(
      (item) => item.label.toLowerCase().includes(q) || item.keywords.toLowerCase().includes(q),
    );
  }, [items, query]);

  const clampedIndex = Math.min(activeIndex, Math.max(0, filtered.length - 1));

  const onKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActiveIndex((prev) => (filtered.length ? (prev + 1) % filtered.length : 0));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActiveIndex((prev) =>
        filtered.length ? (prev - 1 + filtered.length) % filtered.length : 0,
      );
    } else if (event.key === 'Enter' && filtered[clampedIndex]) {
      event.preventDefault();
      void filtered[clampedIndex].run();
    }
  };

  return (
    <Modal
      open={open}
      onCancel={onClose}
      footer={null}
      closable={false}
      width={540}
      className="cmd-palette-modal"
      styles={{ body: { padding: 0 } }}
      destroyOnHidden
    >
      <div className="cmd-search-bar">
        <SearchOutlined className="cmd-search-icon" aria-hidden />
        <input
          ref={inputRef}
          type="text"
          className="cmd-search-input"
          value={query}
          placeholder={t('search')}
          onChange={(e) => {
            setQuery(e.target.value);
            setActiveIndex(0);
          }}
          onKeyDown={onKeyDown}
        />
        <kbd className="cmd-kbd">ESC</kbd>
      </div>

      <div className="cmd-list" role="listbox">
        {filtered.length === 0 ? (
          <div className="cmd-empty">{t('noData') || 'No results'}</div>
        ) : (
          filtered.map((item, idx) => {
            const showGroup = idx === 0 || filtered[idx - 1].group !== item.group;
            const active = idx === clampedIndex;
            return (
              <div key={item.id}>
                {showGroup && <div className="cmd-group-label">{item.group}</div>}
                <button
                  type="button"
                  role="option"
                  aria-selected={active}
                  className={`cmd-item${active ? ' is-active' : ''}`}
                  onMouseEnter={() => setActiveIndex(idx)}
                  onClick={() => void item.run()}
                >
                  <span className="cmd-item-icon">{item.icon}</span>
                  <span className="cmd-item-label">{item.label}</span>
                </button>
              </div>
            );
          })
        )}
      </div>
    </Modal>
  );
}
