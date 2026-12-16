// Settings > Potato Bot > Appearance: pick a theme. A row of small preview cards (the black base with the palette's dots: the accent
// and the bot colours), the chosen one marked with a check as well as a ring. The pick shows at once and is saved with the other settings.
import { useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import { normalizeTheme, THEMES, type ThemeId } from '../../../lib/themes';
import type { RowDef, SettingsEnv } from '../model';
import { SettingBlock } from '../settings-ui';

function ThemePicker({ env }: { env: SettingsEnv }) {
  const saved = normalizeTheme(env.settings.theme);
  const [chosen, setChosen] = useState<ThemeId>(saved);
  useEffect(() => setChosen(saved), [saved]);
  const pick = (id: ThemeId) => {
    if (id === chosen) return;
    setChosen(id);
    env.setError(null);
    env.patch({ theme: id }).catch(() => setChosen(saved));
  };
  return (
    <SettingBlock label="Theme" description="Pick how the app looks. It changes at once and is remembered.">
      <div className="st-themes" role="radiogroup" aria-label={t('Theme')}>
        {THEMES.map((theme) => {
          const on = theme.id === chosen;
          return (
            <button key={theme.id} type="button" role="radio" aria-checked={on} className="st-theme" data-theme-id={theme.id} onClick={() => pick(theme.id)}>
              <span className="st-theme-card" style={{ background: theme.id === 'light' ? '#ffffff' : '#141414', color: theme.id === 'light' ? '#1d1d1f' : '#ffffff' }} aria-hidden="true">
                <span className="st-theme-bar" />
                <span className="st-theme-bar is-short" />
                <span className="st-theme-dots">
                  {(theme.dots.length ? theme.dots : ['#a84f05']).map((c, i) => <span key={i} style={{ background: c }} />)}
                </span>
                {on && (
                  <svg className="st-theme-check" viewBox="0 0 16 16" width="16" height="16" style={{ background: theme.dots[0] ?? '#a84f05', color: theme.id === 'light' ? '#ffffff' : '#141414' }}>
                    <path d="M4 8.5l2.7 2.7L12 5.5" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
                  </svg>
                )}
              </span>
              <span className="st-theme-name">{t(theme.name)}</span>
            </button>
          );
        })}
      </div>
    </SettingBlock>
  );
}

export function makeThemeRows(): RowDef[] {
  return [
    {
      id: 'theme',
      label: t('Theme'),
      hint: t('Pick how the app looks. It changes at once and is remembered.'),
      keywords: 'theme appearance colour color palette dark light look style pastel ocean neon sunset forest',
      group: 'Appearance',
      render: (env) => <ThemePicker env={env} />,
    },
  ];
}
