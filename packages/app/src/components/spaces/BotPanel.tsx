// Spaces: the bots of one space, as grouped lists. Three kinds of control, kept apart:
// everyone (hide a bot on this PC), the bot's owner (their own bot's settings), the space owner (the rules).
import { useEffect, useId, useRef, useState } from 'react';
import { Sheet } from '../cockpit/Sheet';
import {
  spaceBotLocal, spaceBotRemove, spaceBotRules, spacesErrorText, useSpaceBots,
  type BotMode, type SpaceBotList, type SpaceBotPatch, type SpaceBotRow, type SpaceChannel,
} from '../../lib/spaces';
import { AddBotSheet } from './AddBotSheet';
import { botLimit, limitLine } from './botLimit';
import { t } from '../../lib/i18n';

export const NON_OWNER_CHIP = "Bots here can chat and read their memory. Only a bot's owner can use its tools.";
export const waitingText = (name: string) => t("Waiting for the space owner's computer: {name}", { name });
export const answeredText = (n: number, cap: number) => t('Answered {n} of {cap} today.', { n, cap });
export const heldBackText = (n: number) => (n === 1 ? t('Held back 1 reply today because they looked private.') : t('Held back {n} replies today because they looked private.', { n }));
export const MAX_BOTS_PER_PERSON = 10;

type Run = (call: Promise<SpaceBotList>) => Promise<void>;

/** One bot, one card: its name and state in words, then its owner's settings, then what everyone can do (hide it here). */
function BotItem({ bot, canRemove, space, run }: { bot: SpaceBotRow; canRemove: boolean; space: string; run: Run }) {
  const [cap, setCap] = useState(String(bot.dayCap ?? ''));
  const [removing, setRemoving] = useState(false);
  useEffect(() => setCap(String(bot.dayCap ?? '')), [bot.dayCap]);
  const patch = (p: SpaceBotPatch) => void run(spaceBotLocal(space, bot.id, p));
  const commitCap = () => {
    const n = Number(cap);
    if (cap.trim() !== '' && Number.isFinite(n) && n >= 0 && n !== bot.dayCap) patch({ dayCap: Math.floor(n) });
    else setCap(String(bot.dayCap ?? ''));
  };
  return (
    <li className={`ck-spaces-card ck-spaces-bot${bot.muted ? ' is-muted' : ''}`} aria-label={bot.name}>
      <div className="ck-spaces-bot-head">
        <span className="ck-spaces-bot-name">{bot.name}</span>
        <span className="ck-spaces-bot-state">
          <span className="ck-spaces-role">{bot.mine ? t('Your bot') : t('Owner: {name}', { name: bot.ownerName })}</span>
          {bot.silenced && <span className="ck-spaces-role">{t('Silenced')}</span>}
          {bot.muted && <span className="ck-spaces-role">{t('Hidden here')}</span>}
        </span>
      </div>
      {bot.mine && (
        <fieldset className="ck-spaces-bot-own">
          <legend>{t("Your bot's settings")}</legend>
          <div role="radiogroup" aria-label={t('When {name} answers', { name: bot.name })} className="ck-spaces-choice">
            {([['called', 'Only when called'], ['helps', 'When it helps']] as [BotMode, string][]).map(([m, label]) => (
              <label key={m}>
                <input type="radio" name={`mode-${bot.id}`} checked={bot.mode === m} onChange={() => patch({ mode: m })} /> {t(label)}
              </label>
            ))}
          </div>
          <label className="ck-spaces-check">
            <input type="checkbox" role="switch" className="ck-spaces-switch" checked={bot.memory === true}
              onChange={(e) => patch({ memory: e.target.checked })} /> {t('Memory')}
          </label>
          <label className="ck-spaces-field">
            <span>{t('Daily limit')}</span>
            <input type="number" min={0} inputMode="numeric" value={cap} onChange={(e) => setCap(e.target.value)}
              onBlur={commitCap} onKeyDown={(e) => { if (e.key === 'Enter') commitCap(); }} />
          </label>
          <p className="ck-spaces-hint">{answeredText(bot.usedToday, bot.dayCap ?? 0)}</p>
          <p className="ck-spaces-hint">{heldBackText(bot.heldBackToday)}</p>
          <label className="ck-spaces-check">
            <input type="checkbox" role="switch" className="ck-spaces-switch" checked={bot.silenced === true}
              onChange={(e) => patch({ silenced: e.target.checked })} /> {t('Silence this bot')}
          </label>
          <p className="ck-spaces-hint">{t('A silenced bot stays here but answers no one until you turn this off.')}</p>
        </fieldset>
      )}
      <div className="ck-spaces-bot-actions">
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-pressed={bot.muted} onClick={() => patch({ muted: !bot.muted })}>
          {bot.muted ? t('Show on this computer') : t('Hide on this computer')}
        </button>
        {canRemove && !removing && (
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={() => setRemoving(true)}>{t('Remove bot')}</button>
        )}
      </div>
      <p className="ck-spaces-hint">{t('Hiding only changes what you see on this computer. Everyone else still sees this bot.')}</p>
      {removing && (
        <div className="ck-spaces-bot-confirm" role="group" aria-label={t('Remove {name}?', { name: bot.name })}>
          <span>{t('Remove {name} from this space?', { name: bot.name })}</span>
          <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => setRemoving(false)}>{t('Keep')}</button>
          <button type="button" className="ck-btn ck-btn--primary ck-btn--sm is-danger"
            onClick={() => { setRemoving(false); void run(spaceBotRemove(space, bot.id)); }}>{t('Yes, remove')}</button>
        </div>
      )}
    </li>
  );
}

/** The space owner's rules: how many bots each person may have and where bots may speak. */
function OwnerRules({ list, channels, space, run, focusSignal }: { list: SpaceBotList; channels: SpaceChannel[]; space: string; run: Run; focusSignal: number }) {
  const [per, setPer] = useState(list.rules.perPerson);
  const [only, setOnly] = useState<string[] | null>(list.rules.channels);
  const key = JSON.stringify(list.rules);
  useEffect(() => {
    setPer(list.rules.perPerson);
    setOnly(list.rules.channels);
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  const live = channels.filter((c) => !c.archived);
  const perRef = useRef<HTMLSelectElement>(null);
  // The add sheet's "Change Bots per person" lands here: bring the setting into view and focus it.
  useEffect(() => {
    if (focusSignal === 0) return;
    perRef.current?.scrollIntoView?.({ block: 'center' });
    perRef.current?.focus();
  }, [focusSignal]);
  const toggle = (id: string) => setOnly((cur) => {
    const set = new Set(cur ?? []);
    if (set.has(id)) set.delete(id);
    else set.add(id);
    return [...set];
  });
  return (
    <section className="ck-spaces-group ck-spaces-bot-rules" aria-label={t('Space owner settings')}>
      <h3 className="ck-spaces-group-title">{t('Space owner settings')}</h3>
      <div className="ck-spaces-card">
        <label className="ck-spaces-field">
          <span>{t('Bots per person')}</span>
          <select ref={perRef} value={per} onChange={(e) => setPer(Number(e.target.value))}>
            {Array.from({ length: MAX_BOTS_PER_PERSON + 1 }, (_, n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
        <fieldset className="ck-spaces-bot-own">
          <legend>{t('Allowed channels')}</legend>
          <div role="radiogroup" aria-label={t('Allowed channels')} className="ck-spaces-choice">
            <label><input type="radio" name="bot-channels" checked={only === null} onChange={() => setOnly(null)} /> {t('All channels')}</label>
            <label><input type="radio" name="bot-channels" checked={only !== null} onChange={() => setOnly(only ?? live.map((c) => c.id))} /> {t('Only these')}</label>
          </div>
          {only !== null && live.map((c) => (
            <label key={c.id} className="ck-spaces-check">
              <input type="checkbox" checked={only.includes(c.id)} onChange={() => toggle(c.id)} /> # {c.name}
            </label>
          ))}
        </fieldset>
        <div className="ck-spaces-row is-actions">
          <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => void run(spaceBotRules(space, per, only))}>{t('Save bot rules')}</button>
        </div>
      </div>
    </section>
  );
}

export interface BotPanelProps {
  space: string;
  spaceName: string;
  channels: SpaceChannel[];
  onClose: () => void;
}

export function BotPanel({ space, spaceName, channels, onClose }: BotPanelProps) {
  const titleId = useId();
  const api = useSpaceBots(space);
  const [adding, setAdding] = useState(false);
  const [focusRules, setFocusRules] = useState(0);
  const [actionError, setActionError] = useState<string | null>(null);
  const list = api.list;
  const run: Run = async (call) => {
    try {
      api.set(await call);
      setActionError(null);
    } catch (e) {
      setActionError(spacesErrorText(e));
    }
  };
  // The add sheet takes the screen while it is open (one sheet at a time keeps Escape simple).
  if (adding) {
    return (
      <AddBotSheet space={space} list={list} onAdded={(l) => { api.set(l); setActionError(null); }} onClose={() => setAdding(false)}
        onChangeLimit={() => { setAdding(false); setFocusRules((n) => n + 1); }} />
    );
  }
  const limit = botLimit(list);
  const error = actionError ?? api.error;
  const othersBots = list?.bots.some((b) => !b.mine) ?? false;
  return (
    <Sheet labelledBy={titleId} role="dialog" onClose={onClose} className="ck-spaces-sheet is-wide">
      <h2 id={titleId} className="ck-spaces-sheet-title">{t('Bots in {name}', { name: spaceName })}</h2>
      <div className="ck-spaces-sheet-scroll">
        {!list && !error && <p className="ck-spaces-hint" role="status">{t('Loading bots…')}</p>}
        {list && (
          <>
            <p className="ck-spaces-sheet-body ck-spaces-intro">
              {t("Bots here are Potato bots that people added. They answer when someone types @ and their name, and only on their owner's computer.")}
            </p>
            {othersBots && <p className="ck-spaces-chip">{t(NON_OWNER_CHIP)}</p>}
            {list.bots.length === 0 && <p className="ck-spaces-sheet-body">{t('No bots in this space yet.')}</p>}
            {list.bots.length > 0 && (
              <ul className="ck-spaces-bots">
                {list.bots.map((b) => (
                  <BotItem key={b.id} bot={b} space={space} run={run} canRemove={b.mine || list.isOwner} />
                ))}
              </ul>
            )}
            <div className="ck-spaces-card">
              {list.pendingAdd.map((n) => <p key={n} className="ck-spaces-hint" role="status">{waitingText(n)}</p>)}
              {list.addBlocked && <p className="ck-spaces-hint">{list.addBlocked}</p>}
              <div className="ck-spaces-row ck-spaces-addrow">
                {limit && <p className="ck-spaces-row-text">{limitLine(limit)}</p>}
                {/* Stays pressable at the limit: the sheet it opens says what is already here and what to do. */}
                <button type="button" className="ck-btn ck-btn--primary" disabled={list.addBlocked !== null} onClick={() => setAdding(true)}>
                  {t('Add my bot')}
                </button>
              </div>
            </div>
            {list.isOwner && <OwnerRules list={list} channels={channels} space={space} run={run} focusSignal={focusRules} />}
          </>
        )}
      </div>
      {error && <p className="ck-spaces-sheet-status is-error" role="alert">{error}</p>}
      <div className="ck-sheet-actions">
        <button type="button" className="ck-btn ck-btn--secondary" onClick={onClose}>{t('Close')}</button>
      </div>
    </Sheet>
  );
}
