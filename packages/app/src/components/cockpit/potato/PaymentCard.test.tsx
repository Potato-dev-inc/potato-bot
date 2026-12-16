// @vitest-environment jsdom
// The payment card: the bot's site and amount shown as its claim, the page really in front, a choice of saved cards (brand and last
// four only), Fill and pay enabled only when the page in front is the card's site, and one click sends only the card's id.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PotatoDecisionCard } from '../../../lib/potato';
import type { VaultItem } from '../../../lib/vault';
import { PaymentCard, type PaymentCardProps } from './PaymentCard';
import { buttonByText } from './test-helpers';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const SHOP = 'https://shop.example.com';
const CARD: PotatoDecisionCard = { kind: 'question', why: '', choices: ['Fill and pay', 'Not now'], vault: { kind: 'payment', site: SHOP, amount: '$12.50' } };
const SAVED: VaultItem[] = [{ id: 'v3', kind: 'card', title: 'Test card', brand: 'Visa', last4: '4242', exp: '03/30', autoSignIn: false, secrets: ['number', 'cvc'], createdMs: 1, updatedMs: 1 }];

function props(over: Partial<PaymentCardProps> = {}): PaymentCardProps {
  return {
    botName: 'Fish',
    card: CARD,
    text: 'Fish wants to use a saved card on shop.example.com ($12.50)',
    loadOrigin: () => Promise.resolve({ site: SHOP, origin: SHOP, matches: true }),
    loadCards: () => Promise.resolve(SAVED),
    onFill: vi.fn(() => Promise.resolve()),
    onNotNow: vi.fn(() => Promise.resolve()),
    ...over,
  };
}

const show = (p: PaymentCardProps) => act(async () => root.render(<PaymentCard {...p} />));

describe('PaymentCard', () => {
  it('shows the bot\'s claim, the saved card by brand and last four, and fills with one click that sends only the id', async () => {
    const onFill = vi.fn(() => Promise.resolve());
    await show(props({ onFill }));
    expect(host.textContent).toContain('The bot says: shop.example.com, $12.50');
    expect(host.textContent).toContain('Page in front: shop.example.com');
    expect(host.textContent).toContain('Visa •••• 4242');
    expect(host.textContent).toContain('can charge the card');
    expect(host.textContent).toContain('is not shown the number');
    expect(host.querySelector('input')).toBeNull();
    await act(async () => buttonByText(host, 'Fill and pay')!.click());
    expect(onFill).toHaveBeenCalledWith('v3');
  });

  it('keeps Fill and pay off while the page in front is another site', async () => {
    const onFill = vi.fn();
    await show(props({ onFill, loadOrigin: () => Promise.resolve({ site: SHOP, origin: 'https://shop.example.com.evil.test', matches: false }) }));
    expect(host.textContent).toContain('Filling is off');
    expect(buttonByText(host, 'Fill and pay')!.disabled).toBe(true);
    await act(async () => buttonByText(host, 'Fill and pay')!.click());
    expect(onFill).not.toHaveBeenCalled();
  });

  it('says so when there is no saved card, and Not now answers without filling', async () => {
    const onNotNow = vi.fn(() => Promise.resolve());
    await show(props({ loadCards: () => Promise.resolve([]), onNotNow }));
    expect(host.textContent).toContain('You have no saved card');
    expect(buttonByText(host, 'Fill and pay')!.disabled).toBe(true);
    await act(async () => buttonByText(host, 'Not now')!.click());
    expect(onNotNow).toHaveBeenCalled();
  });

  it('shows a sentence when the fill fails and the card stays open', async () => {
    await show(props({ onFill: vi.fn(() => Promise.reject(new Error('PAY_NO_FORM: There is no card form on this page that the app can fill.'))) }));
    await act(async () => buttonByText(host, 'Fill and pay')!.click());
    expect(host.textContent).toContain('no card form');
    expect(buttonByText(host, 'Fill and pay')).toBeDefined();
  });

  it('after the answer it is one plain line', async () => {
    await show(props({ answer: 'choice:0' }));
    expect(host.textContent).toContain('Filled in your card on shop.example.com.');
    expect(buttonByText(host, 'Fill and pay')).toBeUndefined();
  });
});
