// @vitest-environment jsdom
// The "New look" Labs switch is in the Potato Bot page's Labs list (next to Teams) and search finds it. A row missing from
// makePotatoRows' `order` is dropped silently, so this checks the real section, not just the row definition.
import { describe, expect, it } from 'vitest';
import { SECTIONS } from './catalog';
import { searchSections } from './model';

describe('the New look switch in Settings', () => {
  it('is a row of the Potato Bot section, after Teams, and search finds it', () => {
    const ids = SECTIONS.find((s) => s.id === 'potato')!.rows.map((r) => r.id);
    expect(ids).toContain('potato-duet-labs');
    expect(ids.indexOf('potato-duet-labs')).toBe(ids.indexOf('potato-groups-labs') + 1);
    expect(searchSections(SECTIONS, 'New look').flatMap((h) => h.rows.map((r) => r.id))).toContain('potato-duet-labs');
  });
});
