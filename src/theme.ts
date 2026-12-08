import { computed, ref, watchEffect } from 'vue';
import { darkTheme, type GlobalThemeOverrides } from 'naive-ui';
import type { Theme } from './settings';

export const themeMode = ref<Theme>('system');

const media = typeof window !== 'undefined' && typeof window.matchMedia === 'function'
  ? window.matchMedia('(prefers-color-scheme: dark)')
  : null;

const systemDark = ref(media?.matches ?? false);

if (media) {
  const onChange = (event: MediaQueryListEvent) => {
    systemDark.value = event.matches;
  };
  media.addEventListener('change', onChange);
}

export const isDark = computed(() => (
  themeMode.value === 'dark' || (themeMode.value === 'system' && systemDark.value)
));

watchEffect(() => {
  if (typeof document === 'undefined') return;
  document.documentElement.dataset.theme = isDark.value ? 'dark' : 'light';
});

export const naiveTheme = computed(() => (isDark.value ? darkTheme : null));

const FONT_FAMILY = '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei", system-ui, sans-serif';

const LIGHT_OVERRIDES: GlobalThemeOverrides = {
  common: {
    fontFamily: FONT_FAMILY,
    fontSize: '13px',
    fontSizeSmall: '12.5px',
    fontSizeTiny: '11.5px',
    heightTiny: '22px',
    heightSmall: '28px',
    heightMedium: '32px',
    borderRadius: '6px',
    borderRadiusSmall: '5px',
    primaryColor: '#225cbd',
    primaryColorHover: '#1953b1',
    primaryColorPressed: '#14418a',
    primaryColorSuppl: '#225cbd',
    infoColor: '#225cbd',
    infoColorHover: '#1953b1',
    infoColorPressed: '#14418a',
    successColor: '#096b54',
    successColorHover: '#0c8266',
    successColorPressed: '#075442',
    warningColor: '#b87010',
    warningColorHover: '#cc7f16',
    warningColorPressed: '#965a0b',
    errorColor: '#b82e3e',
    errorColorHover: '#cc3749',
    errorColorPressed: '#962230',
    textColorBase: '#142538',
    textColor1: '#142538',
    textColor2: '#293e54',
    textColor3: '#506478',
    placeholderColor: '#7d90a4',
    borderColor: '#c7d4e2',
    dividerColor: '#dce4ed',
    hoverColor: '#edf3fb',
    inputColor: '#ffffff',
    inputColorDisabled: '#f3f6f9',
    cardColor: '#ffffff',
    modalColor: '#ffffff',
    popoverColor: '#ffffff',
    bodyColor: '#f3f6f9',
  },
  Button: {
    paddingSmall: '0 11px',
    paddingTiny: '0 7px',
    fontWeight: '600',
    borderRadiusSmall: '6px',
  },
  Input: {
    borderRadius: '6px',
    border: '1px solid #c2d0df',
    borderHover: '1px solid #6b95d6',
    borderFocus: '1px solid #225cbd',
    boxShadowFocus: '0 0 0 2px rgba(34, 92, 189, 0.16)',
  },
  Select: {
    peers: {
      InternalSelection: {
        borderRadius: '6px',
        border: '1px solid #c2d0df',
        borderHover: '1px solid #6b95d6',
        borderFocus: '1px solid #225cbd',
        borderActive: '1px solid #225cbd',
        boxShadowFocus: '0 0 0 2px rgba(34, 92, 189, 0.16)',
        boxShadowActive: '0 0 0 2px rgba(34, 92, 189, 0.16)',
      },
      InternalSelectMenu: {
        borderRadius: '8px',
        optionHeightSmall: '28px',
        optionFontSizeSmall: '12.5px',
      },
    },
  },
  Card: {
    borderRadius: '12px',
    paddingSmall: '14px 16px',
    titleFontSizeSmall: '15px',
    titleFontWeight: '700',
  },
  Tooltip: {
    borderRadius: '6px',
    padding: '5px 9px',
    fontSize: '11.5px',
  },
  Popover: {
    borderRadius: '8px',
    padding: '10px 12px',
  },
  Message: {
    borderRadius: '8px',
    padding: '8px 14px',
    fontSize: '12.5px',
  },
};

const DARK_OVERRIDES: GlobalThemeOverrides = {
  common: {
    fontFamily: FONT_FAMILY,
    fontSize: '13px',
    fontSizeSmall: '12.5px',
    fontSizeTiny: '11.5px',
    heightTiny: '22px',
    heightSmall: '28px',
    heightMedium: '32px',
    borderRadius: '6px',
    borderRadiusSmall: '5px',
    primaryColor: '#5b94ff',
    primaryColorHover: '#7aa9ff',
    primaryColorPressed: '#3e78eb',
    primaryColorSuppl: '#5b94ff',
    infoColor: '#5b94ff',
    infoColorHover: '#7aa9ff',
    infoColorPressed: '#3e78eb',
    successColor: '#63d6b4',
    successColorHover: '#83e2c6',
    successColorPressed: '#45b896',
    warningColor: '#f5b864',
    warningColorHover: '#ffd08a',
    warningColorPressed: '#d99a44',
    errorColor: '#f28290',
    errorColorHover: '#ffa0ac',
    errorColorPressed: '#d66272',
    baseColor: '#101822',
    bodyColor: '#101822',
    cardColor: '#172331',
    modalColor: '#172331',
    popoverColor: '#1b293a',
    tableColor: '#172331',
    inputColor: '#131e2b',
    inputColorDisabled: '#162230',
    borderColor: '#33485e',
    dividerColor: '#2d4054',
    hoverColor: '#223347',
    textColorBase: '#edf3fa',
    textColor1: '#edf3fa',
    textColor2: '#d5e1ee',
    textColor3: '#9ab0c7',
    placeholderColor: '#6c839c',
  },
  Button: {
    paddingSmall: '0 11px',
    paddingTiny: '0 7px',
    fontWeight: '600',
    borderRadiusSmall: '6px',
    textColorPrimary: '#0c1624',
    textColorHoverPrimary: '#0c1624',
    textColorPressedPrimary: '#0c1624',
    textColorFocusPrimary: '#0c1624',
  },
  Input: {
    borderRadius: '6px',
    border: '1px solid #354b62',
    borderHover: '1px solid #5b94ff',
    borderFocus: '1px solid #7aa9ff',
    boxShadowFocus: '0 0 0 2px rgba(91, 148, 255, 0.22)',
  },
  Select: {
    peers: {
      InternalSelection: {
        borderRadius: '6px',
        border: '1px solid #354b62',
        borderHover: '1px solid #5b94ff',
        borderFocus: '1px solid #7aa9ff',
        borderActive: '1px solid #7aa9ff',
        boxShadowFocus: '0 0 0 2px rgba(91, 148, 255, 0.22)',
        boxShadowActive: '0 0 0 2px rgba(91, 148, 255, 0.22)',
      },
      InternalSelectMenu: {
        borderRadius: '8px',
        optionHeightSmall: '28px',
        optionFontSizeSmall: '12.5px',
      },
    },
  },
  Card: {
    borderRadius: '12px',
    paddingSmall: '14px 16px',
    titleFontSizeSmall: '15px',
    titleFontWeight: '700',
  },
  Tooltip: {
    borderRadius: '6px',
    padding: '5px 9px',
    fontSize: '11.5px',
  },
  Popover: {
    borderRadius: '8px',
    padding: '10px 12px',
  },
  Message: {
    borderRadius: '8px',
    padding: '8px 14px',
    fontSize: '12.5px',
  },
};

export const themeOverrides = computed<GlobalThemeOverrides>(() => (
  isDark.value ? DARK_OVERRIDES : LIGHT_OVERRIDES
));
