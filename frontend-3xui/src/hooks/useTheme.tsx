import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useState,
} from 'react';
import type { ReactNode } from 'react';
import { theme as antdTheme } from 'antd';
import type { ThemeConfig } from 'antd';

export type ThemeMode = 'system' | 'light' | 'dark' | 'ultra';

const STORAGE_MODE = 'lumen-theme-mode';
const STORAGE_DARK = 'dark-mode-v2';
const STORAGE_ULTRA = 'isUltraDarkThemeEnabled';

function readSystemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return true;
  }
  return window.matchMedia('(prefers-color-scheme: dark)').matches;
}

function readInitialMode(): ThemeMode {
  try {
    const saved = localStorage.getItem(STORAGE_MODE);
    if (saved === 'system' || saved === 'light' || saved === 'dark' || saved === 'ultra') {
      return saved;
    }
    const legacyDark = localStorage.getItem(STORAGE_DARK);
    const legacyUltra = localStorage.getItem(STORAGE_ULTRA);
    if (legacyDark !== null) {
      if (legacyDark === 'true') {
        return legacyUltra === 'true' ? 'ultra' : 'dark';
      }
      return 'light';
    }
  } catch {}
  return 'system';
}

function resolveEffective(mode: ThemeMode, systemDark: boolean): { isDark: boolean; isUltra: boolean } {
  if (mode === 'system') return { isDark: systemDark, isUltra: false };
  if (mode === 'light') return { isDark: false, isUltra: false };
  if (mode === 'ultra') return { isDark: true, isUltra: true };
  return { isDark: true, isUltra: false };
}

function applyDom(isDark: boolean, isUltra: boolean) {
  document.body.classList.remove('dark', 'light');
  document.body.classList.add(isDark ? 'dark' : 'light');
  document.documentElement.style.colorScheme = isDark ? 'dark' : 'light';
  if (isDark && isUltra) {
    document.documentElement.setAttribute('data-theme', 'ultra-dark');
  } else {
    document.documentElement.removeAttribute('data-theme');
  }
  const msg = document.getElementById('message');
  if (msg) {
    msg.classList.remove('dark', 'light');
    msg.classList.add(isDark ? 'dark' : 'light');
  }
}

// Apply theme before React mounts to prevent flash of unstyled content.
const initialMode = readInitialMode();
const initialSystemDark = readSystemPrefersDark();
const initialEffective = resolveEffective(initialMode, initialSystemDark);
applyDom(initialEffective.isDark, initialEffective.isUltra);

const FONT_FAMILY =
  '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", sans-serif';
const FONT_FAMILY_CODE =
  'ui-monospace, SFMono-Regular, "Cascadia Mono", "JetBrains Mono", Menlo, Monaco, Consolas, monospace';

const SHARED_GEOMETRY_TOKENS = {
  fontFamily: FONT_FAMILY,
  fontFamilyCode: FONT_FAMILY_CODE,
  fontSize: 14,
  borderRadius: 8,
  borderRadiusLG: 12,
  borderRadiusSM: 6,
  borderRadiusXS: 4,
  controlHeight: 36,
  controlHeightLG: 42,
  controlHeightSM: 28,
  motionDurationFast: '0.12s',
  motionDurationMid: '0.18s',
  motionDurationSlow: '0.24s',
};

// Light: Clean Cyan/Teal Daylight (WCAG 2.2 AA compliant)
const LIGHT_TOKENS = {
  colorBgBase: '#f3f9fc',
  colorBgLayout: '#f3f9fc',
  colorBgContainer: '#ffffff',
  colorBgElevated: '#ffffff',
  colorBgSpotlight: '#0f172a',
  colorText: '#0f172a',
  colorTextSecondary: '#475569',
  colorTextTertiary: '#64748b',
  colorTextQuaternary: '#94a3b8',
  colorTextDescription: '#475569',
  colorTextPlaceholder: '#94a3b8',
  colorBorder: '#cce7f0',
  colorBorderSecondary: '#e5f3f8',
  colorSplit: '#d9eef5',
  colorFillAlter: '#f4fafd',
  colorFillSecondary: '#e8f5fa',
  colorFillTertiary: '#f2f9fc',
  colorPrimary: '#0891b2',
  colorPrimaryHover: '#0e7490',
  colorPrimaryActive: '#155e75',
  colorInfo: '#0284c7',
  colorSuccess: '#059669',
  colorSuccessText: '#047857',
  colorWarning: '#d97706',
  colorError: '#dc2626',
  colorErrorText: '#b91c1c',
  colorLink: '#0891b2',
  colorLinkHover: '#0e7490',
};

// Dark: Modern Neutral Carbon + Cyan/Teal Accent
const DARK_TOKENS = {
  colorBgBase: '#09090b',
  colorBgLayout: '#09090b',
  colorBgContainer: '#111114',
  colorBgElevated: '#18181b',
  colorBgSpotlight: '#27272a',
  colorText: '#f4f4f5',
  colorTextSecondary: '#a1a1aa',
  colorTextTertiary: '#71717a',
  colorTextQuaternary: '#52525b',
  colorTextDescription: '#a1a1aa',
  colorTextPlaceholder: '#71717a',
  colorBorder: 'rgba(255, 255, 255, 0.10)',
  colorBorderSecondary: 'rgba(255, 255, 255, 0.06)',
  colorSplit: 'rgba(255, 255, 255, 0.08)',
  colorFillAlter: 'rgba(255, 255, 255, 0.03)',
  colorFillSecondary: 'rgba(255, 255, 255, 0.06)',
  colorFillTertiary: 'rgba(255, 255, 255, 0.04)',
  colorPrimary: '#0891b2',
  colorPrimaryHover: '#06b6d4',
  colorPrimaryActive: '#0e7490',
  colorInfo: '#38bdf8',
  colorSuccess: '#10b981',
  colorWarning: '#f59e0b',
  colorError: '#f43f5e',
  colorLink: '#22d3ee',
  colorLinkHover: '#67e8f9',
};

// Ultra-Dark: True OLED Black
const ULTRA_DARK_TOKENS = {
  ...DARK_TOKENS,
  colorBgBase: '#000000',
  colorBgLayout: '#000000',
  colorBgContainer: '#09090b',
  colorBgElevated: '#121215',
  colorBorder: 'rgba(255, 255, 255, 0.09)',
  colorBorderSecondary: 'rgba(255, 255, 255, 0.05)',
};

const LIGHT_LAYOUT_TOKENS = {
  bodyBg: '#f3f9fc',
  headerBg: '#ffffff',
  headerColor: '#0f172a',
  footerBg: '#f3f9fc',
  siderBg: '#ffffff',
  triggerBg: '#e8f5fa',
  triggerColor: '#0f172a',
};

const DARK_LAYOUT_TOKENS = {
  bodyBg: '#09090b',
  headerBg: '#0c0c0f',
  headerColor: '#f4f4f5',
  footerBg: '#09090b',
  siderBg: '#0c0c0f',
  triggerBg: '#18181b',
  triggerColor: '#f4f4f5',
};

const ULTRA_DARK_LAYOUT_TOKENS = {
  bodyBg: '#000000',
  headerBg: '#050507',
  headerColor: '#f4f4f5',
  footerBg: '#000000',
  siderBg: '#050507',
  triggerBg: '#121215',
  triggerColor: '#f4f4f5',
};

const LIGHT_MENU_TOKENS = {
  itemBg: 'transparent',
  subMenuItemBg: 'transparent',
  itemColor: '#475569',
  itemHoverBg: 'rgba(8, 145, 178, 0.06)',
  itemHoverColor: '#0f172a',
  itemSelectedBg: 'rgba(8, 145, 178, 0.10)',
  itemSelectedColor: '#0e7490',
  itemBorderRadius: 8,
  itemHeight: 38,
};

const DARK_MENU_TOKENS = {
  darkItemBg: 'transparent',
  darkSubMenuItemBg: 'transparent',
  darkPopupBg: '#18181b',
  darkItemColor: '#a1a1aa',
  darkItemHoverBg: 'rgba(255, 255, 255, 0.06)',
  darkItemHoverColor: '#f4f4f5',
  darkItemSelectedBg: 'rgba(6, 182, 212, 0.14)',
  darkItemSelectedColor: '#22d3ee',
  itemBorderRadius: 8,
  itemHeight: 38,
};

const ULTRA_DARK_MENU_TOKENS = {
  ...DARK_MENU_TOKENS,
  darkPopupBg: '#121215',
  darkItemSelectedBg: 'rgba(6, 182, 212, 0.16)',
};

const LIGHT_CARD_TOKENS = {
  colorBorderSecondary: '#cce7f0',
  headerFontSize: 15,
};

const DARK_CARD_TOKENS = {
  colorBorderSecondary: 'rgba(255, 255, 255, 0.08)',
  headerFontSize: 15,
};

const ULTRA_DARK_CARD_TOKENS = {
  colorBorderSecondary: 'rgba(255, 255, 255, 0.07)',
  headerFontSize: 15,
};

const LIGHT_TABLE_TOKENS = {
  headerBg: '#f2f9fc',
  headerColor: '#335568',
  headerSplitColor: 'transparent',
  borderColor: '#e5f3f8',
  rowHoverBg: '#f4fafd',
  rowSelectedBg: 'rgba(8, 145, 178, 0.08)',
  rowSelectedHoverBg: 'rgba(8, 145, 178, 0.12)',
  cellPaddingBlock: 12,
  cellPaddingInline: 16,
};

const DARK_TABLE_TOKENS = {
  headerBg: 'rgba(255, 255, 255, 0.025)',
  headerColor: '#a1a1aa',
  headerSplitColor: 'transparent',
  borderColor: 'rgba(255, 255, 255, 0.06)',
  rowHoverBg: 'rgba(255, 255, 255, 0.03)',
  rowSelectedBg: 'rgba(6, 182, 212, 0.12)',
  rowSelectedHoverBg: 'rgba(6, 182, 212, 0.18)',
  cellPaddingBlock: 12,
  cellPaddingInline: 16,
};

const STATISTIC_TOKENS = {
  contentFontSize: 22,
  titleFontSize: 12,
};

const BUTTON_TOKENS = {
  fontWeight: 500,
  primaryShadow: '0 1px 2px rgba(0, 0, 0, 0.12)',
  defaultShadow: '0 1px 2px rgba(0, 0, 0, 0.04)',
};

const SHARED_STYLE_CONFIG = {
  hashed: false,
  cssVar: { key: 'xui' },
} as const;

export function buildAntdThemeConfig(isDark: boolean, isUltra: boolean): ThemeConfig {
  if (!isDark) {
    return {
      ...SHARED_STYLE_CONFIG,
      algorithm: antdTheme.defaultAlgorithm,
      token: { ...SHARED_GEOMETRY_TOKENS, ...LIGHT_TOKENS },
      components: {
        Layout: LIGHT_LAYOUT_TOKENS,
        Menu: LIGHT_MENU_TOKENS,
        Card: LIGHT_CARD_TOKENS,
        Table: LIGHT_TABLE_TOKENS,
        Statistic: STATISTIC_TOKENS,
        Button: BUTTON_TOKENS,
      },
    };
  }
  return {
    ...SHARED_STYLE_CONFIG,
    algorithm: antdTheme.darkAlgorithm,
    token: {
      ...SHARED_GEOMETRY_TOKENS,
      ...(isUltra ? ULTRA_DARK_TOKENS : DARK_TOKENS),
    },
    components: {
      Layout: isUltra ? ULTRA_DARK_LAYOUT_TOKENS : DARK_LAYOUT_TOKENS,
      Menu: isUltra ? ULTRA_DARK_MENU_TOKENS : DARK_MENU_TOKENS,
      Card: isUltra ? ULTRA_DARK_CARD_TOKENS : DARK_CARD_TOKENS,
      Table: DARK_TABLE_TOKENS,
      Statistic: STATISTIC_TOKENS,
      Button: BUTTON_TOKENS,
    },
  };
}

export function pauseAnimationsUntilLeave(elementId: string): void {
  document.documentElement.setAttribute('data-theme-animations', 'off');
  const el = document.getElementById(elementId);
  if (!el) return;
  const restore = () => {
    document.documentElement.removeAttribute('data-theme-animations');
    el.removeEventListener('mouseleave', restore);
    el.removeEventListener('touchend', restore);
  };
  el.addEventListener('mouseleave', restore);
  el.addEventListener('touchend', restore);
}

const MODE_ORDER: ThemeMode[] = ['system', 'light', 'dark', 'ultra'];

interface ThemeContextValue {
  themeMode: ThemeMode;
  setThemeMode: (mode: ThemeMode) => void;
  cycleThemeMode: () => void;
  isDark: boolean;
  isUltra: boolean;
  toggleTheme: () => void;
  toggleUltra: () => void;
  antdThemeConfig: ThemeConfig;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [themeMode, setThemeModeState] = useState<ThemeMode>(initialMode);
  const [systemDark, setSystemDark] = useState<boolean>(initialSystemDark);

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const { isDark, isUltra } = useMemo(
    () => resolveEffective(themeMode, systemDark),
    [themeMode, systemDark],
  );

  useLayoutEffect(() => {
    applyDom(isDark, isUltra);
    try {
      localStorage.setItem(STORAGE_MODE, themeMode);
      localStorage.setItem(STORAGE_DARK, String(isDark));
      localStorage.setItem(STORAGE_ULTRA, String(isUltra));
    } catch {}
  }, [themeMode, isDark, isUltra]);

  const setThemeMode = useCallback((mode: ThemeMode) => {
    setThemeModeState(mode);
  }, []);

  const cycleThemeMode = useCallback(() => {
    setThemeModeState((prev) => MODE_ORDER[(MODE_ORDER.indexOf(prev) + 1) % MODE_ORDER.length]);
  }, []);

  const toggleTheme = useCallback(() => {
    setThemeModeState((prev) => {
      const eff = resolveEffective(prev, readSystemPrefersDark());
      return eff.isDark ? 'light' : 'dark';
    });
  }, []);

  const toggleUltra = useCallback(() => {
    setThemeModeState((prev) => (prev === 'ultra' ? 'dark' : 'ultra'));
  }, []);

  const antdThemeConfig = useMemo(() => buildAntdThemeConfig(isDark, isUltra), [isDark, isUltra]);

  const value = useMemo<ThemeContextValue>(
    () => ({
      themeMode,
      setThemeMode,
      cycleThemeMode,
      isDark,
      isUltra,
      toggleTheme,
      toggleUltra,
      antdThemeConfig,
    }),
    [
      themeMode,
      setThemeMode,
      cycleThemeMode,
      isDark,
      isUltra,
      toggleTheme,
      toggleUltra,
      antdThemeConfig,
    ],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error('useTheme must be used inside <ThemeProvider>');
  return ctx;
}
