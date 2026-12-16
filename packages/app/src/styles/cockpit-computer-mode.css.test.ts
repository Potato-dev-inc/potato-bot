// @vitest-environment node
// Computer mode's layout: the screen has no padding or margin, the live screen fills it (no band), and the app grid
// drops the sidebar column while the mode is shown.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const css = readFileSync(fileURLToPath(new URL('./cockpit-computer-mode.css', import.meta.url)), 'utf8').replace(/\r\n/g, '\n');

function ruleBody(selector: string): string {
  const start = css.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThan(-1);
  return css.slice(start, css.indexOf('}', start));
}

describe('Computer mode layout', () => {
  it('has no padding or margin around the screen', () => {
    expect(ruleBody('.cockpit .ck-computer-mode-screen')).not.toMatch(/padding|margin/);
  });

  it('fills the screen with the live frame', () => {
    expect(ruleBody('.cockpit .ck-computer-mode-frame')).toMatch(/position:\s*absolute/);
    const frame = ruleBody('.cockpit .ck-computer-mode-frame');
    expect(frame).toMatch(/inset:\s*0/);
    expect(frame).toMatch(/width:\s*100%/);
    expect(frame).toMatch(/height:\s*100%/);
  });

  it('drops the sidebar column while the mode is shown', () => {
    expect(ruleBody('.cockpit.ck-cockpit--computer')).toMatch(/grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  });
});
