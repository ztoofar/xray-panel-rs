import { createContext, useCallback, useContext, useLayoutEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { theme as antdTheme } from 'antd';
import type { ThemeConfig } from 'antd';

// v2: the panel now ships a dark sci-fi theme by default. The new key applies
// it once on upgrade without ignoring later theme toggles.
const STORAGE_DARK = 'dark-mode-v2';
const STORAGE_ULTRA = 'isUltraDarkThemeEnabled';

function readBool(key: string, fallback: boolean): boolean {
  const raw = localStorage.getItem(key);
  if (raw === null) return fallback;
  return raw === 'true';
}

function applyDom(isDark: boolean, isUltra: boolean) {
  document.body.classList.remove('dark', 'light');
  document.body.classList.add(isDark ? 'dark' : 'light');
  // Native scrollbars read color-scheme, not the body class.
  document.documentElement.style.colorScheme = isDark ? 'dark' : 'light';
  if (isUltra) {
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

// module load so the document is in the right theme before React mounts.
const initialDark = readBool(STORAGE_DARK, true);
const initialUltra = readBool(STORAGE_ULTRA, false);
applyDom(initialDark, initialUltra);

const LIGHT_TOKENS = {
  colorBgBase: '#f8fafc',
  colorBgLayout: '#f8fafc',
  colorBgContainer: '#ffffff',
  colorBgElevated: '#ffffff',
  colorText: '#0f172a',
  colorTextSecondary: '#475569',
  colorBorder: '#e2e8f0',
  colorBorderSecondary: '#eef2f6',
};
const DARK_TOKENS = {
  colorBgBase: '#09090b',
  colorBgLayout: '#09090b',
  colorBgContainer: '#111114',
  colorBgElevated: '#16161a',
  colorText: '#f4f4f5',
  colorTextSecondary: '#a1a1aa',
  colorTextTertiary: '#71717a',
  colorBorder: '#27272a',
  colorBorderSecondary: 'rgba(255, 255, 255, 0.08)',
};
const ULTRA_DARK_TOKENS = {
  colorBgBase: '#000000',
  colorBgLayout: '#000000',
  colorBgContainer: '#08080a',
  colorBgElevated: '#0e0e12',
  colorText: '#fafafa',
  colorTextSecondary: '#9898a0',
  colorTextTertiary: '#66666e',
  colorBorder: '#1e1e24',
  colorBorderSecondary: 'rgba(255, 255, 255, 0.065)',
};
const LIGHT_LAYOUT_TOKENS = {
  bodyBg: '#f8fafc',
  headerBg: '#ffffff',
  headerColor: '#0f172a',
  footerBg: '#f8fafc',
  siderBg: '#ffffff',
  triggerBg: '#f1f5f9',
  triggerColor: '#0f172a',
};
const DARK_LAYOUT_TOKENS = {
  bodyBg: '#09090b',
  headerBg: '#0c0c0f',
  headerColor: '#f4f4f5',
  footerBg: '#09090b',
  siderBg: '#0c0c0f',
  triggerBg: '#16161a',
  triggerColor: '#f4f4f5',
};
const ULTRA_DARK_LAYOUT_TOKENS = {
  bodyBg: '#000000',
  headerBg: '#030304',
  headerColor: '#fafafa',
  footerBg: '#000000',
  siderBg: '#030304',
  triggerBg: '#0e0e12',
  triggerColor: '#fafafa',
};
const LIGHT_MENU_TOKENS = {
  itemBg: '#ffffff',
  itemHoverBg: 'rgba(15, 23, 42, 0.045)',
  itemSelectedBg: 'rgba(79, 70, 229, 0.09)',
  itemSelectedColor: '#4f46e5',
};
const DARK_MENU_TOKENS = {
  darkItemBg: '#0c0c0f',
  darkSubMenuItemBg: '#09090b',
  darkPopupBg: '#16161a',
  darkItemColor: '#a1a1aa',
  darkItemHoverBg: 'rgba(255, 255, 255, 0.05)',
  darkItemSelectedBg: 'rgba(99, 102, 241, 0.14)',
  darkItemSelectedColor: '#a5b4fc',
};
const ULTRA_DARK_MENU_TOKENS = {
  darkItemBg: '#030304',
  darkSubMenuItemBg: '#000000',
  darkPopupBg: '#0e0e12',
  darkItemColor: '#9898a0',
  darkItemHoverBg: 'rgba(255, 255, 255, 0.045)',
  darkItemSelectedBg: 'rgba(129, 140, 248, 0.14)',
  darkItemSelectedColor: '#a5b4fc',
};
const LIGHT_CARD_TOKENS = {
  colorBorderSecondary: '#e2e8f0',
};
const DARK_CARD_TOKENS = {
  colorBorderSecondary: 'rgba(255, 255, 255, 0.08)',
};
const ULTRA_DARK_CARD_TOKENS = {
  colorBorderSecondary: 'rgba(255, 255, 255, 0.065)',
};
const STATISTIC_TOKENS = {
  contentFontSize: 17,
  titleFontSize: 11,
};
const LIGHT_CONTRAST_TOKENS = {
  colorTextDescription: '#64748b',
  colorTextTertiary: '#64748b',
  colorTextPlaceholder: '#94a3b8',
  colorError: '#e11d48',
  colorErrorText: '#be123c',
  colorSuccessText: '#047857',
};
// Modern engineering accents: refined indigo on neutral zinc/slate surfaces.
const LIGHT_ACCENT_TOKENS = {
  colorPrimary: '#4f46e5',
  colorPrimaryHover: '#4338ca',
  colorPrimaryActive: '#3730a3',
  colorInfo: '#0284c7',
  colorSuccess: '#059669',
  colorWarning: '#d97706',
  colorError: '#e11d48',
  borderRadius: 8,
  borderRadiusLG: 12,
};
const DARK_ACCENT_TOKENS = {
  colorPrimary: '#6366f1',
  colorPrimaryHover: '#818cf8',
  colorPrimaryActive: '#4f46e5',
  colorInfo: '#38bdf8',
  colorSuccess: '#10b981',
  colorWarning: '#f59e0b',
  colorError: '#f43f5e',
  borderRadius: 8,
  borderRadiusLG: 12,
};

// hashed:false drops the `:where(.css-<hash>)` wrapper antd puts around every
// rule. It costs nothing in specificity — `:where()` contributes zero, so the
// panel's own `.ant-*` overrides still win — and it removes roughly 5,700
// wrappers, 16% of the generated stylesheet, from what the browser has to parse.
//
// cssVar.key pins the CSS-variable scope. Every panel page mounts its own
// ConfigProvider (there is no root one), and without a fixed key each mints a
// fresh useId-derived scope, so navigating re-serialises and re-injects the whole
// token block under a new class instead of reusing the one already in the head.
const SHARED_STYLE_CONFIG = {
  hashed: false,
  cssVar: { key: 'xui' },
} as const;

export function buildAntdThemeConfig(isDark: boolean, isUltra: boolean): ThemeConfig {
  if (!isDark) {
    return {
      ...SHARED_STYLE_CONFIG,
      algorithm: antdTheme.defaultAlgorithm,
      token: { ...LIGHT_TOKENS, ...LIGHT_ACCENT_TOKENS, ...LIGHT_CONTRAST_TOKENS },
      components: {
        Layout: LIGHT_LAYOUT_TOKENS,
        Menu: LIGHT_MENU_TOKENS,
        Card: LIGHT_CARD_TOKENS,
        Statistic: STATISTIC_TOKENS,
      },
    };
  }
  return {
    ...SHARED_STYLE_CONFIG,
    algorithm: antdTheme.darkAlgorithm,
    token: {
      ...(isUltra ? ULTRA_DARK_TOKENS : DARK_TOKENS),
      ...DARK_ACCENT_TOKENS,
    },
    components: {
      Layout: isUltra ? ULTRA_DARK_LAYOUT_TOKENS : DARK_LAYOUT_TOKENS,
      Menu: isUltra ? ULTRA_DARK_MENU_TOKENS : DARK_MENU_TOKENS,
      Card: isUltra ? ULTRA_DARK_CARD_TOKENS : DARK_CARD_TOKENS,
      Statistic: STATISTIC_TOKENS,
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

interface ThemeContextValue {
  isDark: boolean;
  isUltra: boolean;
  toggleTheme: () => void;
  toggleUltra: () => void;
  antdThemeConfig: ThemeConfig;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [isDark, setIsDark] = useState<boolean>(initialDark);
  const [isUltra, setIsUltra] = useState<boolean>(initialUltra);

  useLayoutEffect(() => {
    applyDom(isDark, isUltra);
    localStorage.setItem(STORAGE_DARK, String(isDark));
    localStorage.setItem(STORAGE_ULTRA, String(isUltra));
  }, [isDark, isUltra]);

  const toggleTheme = useCallback(() => setIsDark((v) => !v), []);
  const toggleUltra = useCallback(() => setIsUltra((v) => !v), []);

  const antdThemeConfig = useMemo(() => buildAntdThemeConfig(isDark, isUltra), [isDark, isUltra]);

  const value = useMemo<ThemeContextValue>(
    () => ({ isDark, isUltra, toggleTheme, toggleUltra, antdThemeConfig }),
    [isDark, isUltra, toggleTheme, toggleUltra, antdThemeConfig],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error('useTheme must be used inside <ThemeProvider>');
  return ctx;
}
