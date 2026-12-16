// A headless page for the Life screens at the real ~300 px panel width, with fake data only. Dev tool, not shipped.
// ?theme=light|dark &lang=en|zh-TW &show=life|know|watches|notebook
import { createRoot } from 'react-dom/client';
import { setLocalePref } from '../lib/i18n';
import { fakeLifeTransport, fakeWatchTransport } from '../lib/potato-life-screen';
import '../styles/cockpit.css';
import { LifeTab } from '../components/cockpit/potato/LifeTab';
import { WatchesSection } from '../components/cockpit/potato/WatchesSection';

const q = new URLSearchParams(location.search);
setLocalePref(q.get('lang') === 'zh-TW' ? 'zh-TW' : 'en');
const now = Date.now();
const book = (id: string, title: string, summary: string, todos = true) => ({
  id, title, summary, status: 'active' as const, updatedAt: now,
  todos: todos ? [
    { id: 't1', text: 'Hand in the essay for Ethics', due: '2026-12-14', done: false, source: 'chat 3 Dec', guess: false },
    { id: 't2', text: 'Buy the stats textbook', done: false, source: 'Tronclass', guess: true },
    { id: 't3', text: 'Pay the lab fee', done: true, source: 'chat 1 Dec', guess: false },
  ] : [],
  people: [{ id: 'p1', name: 'Ms Lin', note: 'Maths teacher', waitingFor: 'the grade' }],
  dates: [{ id: 'd1', date: '2026-12-20', text: 'Final exam', source: 'school site' }],
  notes: [{ id: 'n1', at: '2026-12-03', text: 'Library closes early in exam week', source: 'chat 3 Dec', guess: false }],
  sources: [], rules: [],
});
const life = fakeLifeTransport({
  notebooks: [book('a', 'School', 'Second year, three classes this term.'), book('b', 'My web dev agency', 'Two clients, one invoice waiting.'), { ...book('c', 'Old job', '', false), status: 'archived' }],
  facts: [{ id: 'f1', text: 'Studies at Tamkang University', kind: 'school', source: 'chat 3 Dec', savedAt: now - 8 * 864e5 }, { id: 'f2', text: 'Lives in Taipei', kind: 'city', source: 'chat 1 Dec', savedAt: now - 10 * 864e5 }],
  sites: [{ app: 'tw.school', label: 'Tronclass', site: 'https://tronclass.example.edu/login', confirmedAt: now - 7 * 864e5 }],
});
const zh = q.get('lang') === 'zh-TW';
const w = { bot: 'demo', keywords: [], job: '', orders: '', maxPerDay: 20, enabled: true, wokeToday: 0, lastWokeAt: now - 3e5, lastSeenAt: now - 18e4 };
const watch = fakeWatchTransport([
  { ...w, id: 'w1', package: 'tw.line', appName: 'LINE', wokeToday: 4, dismissedToday: 3, askedToday: 1 },
  { ...w, id: 'w2', package: 'tw.shop', appName: 'Shopee', roomName: zh ? '小店團隊' : 'Shop team', orders: zh ? '看看是不是訂單，是的話列出要打包的東西。' : 'Check if it is an order, and list what to pack.', wokeToday: 5, dismissedToday: 3, workedToday: 2 },
  { ...w, id: 'w3', package: 'tw.school', appName: 'Tronclass', job: zh ? '把新作業加到待辦' : 'Add new homework to my to-dos', maxPerDay: 5, quietFrom: '22:00', quietTo: '07:00', wokeToday: 5, dismissedToday: 5 },
]);
const bot = { id: 'demo', name: 'Nimbus' };
const show = q.get('show') ?? 'life';
const empty = q.get('state');

function Page() {
  const lt = empty === 'empty' ? fakeLifeTransport() : empty === 'error' ? fakeLifeTransport({}, 'disk problem') : empty === 'off' ? fakeLifeTransport({}, 'POTATO_LIFE_OFF') : life;
  const wt = empty === 'empty' ? fakeWatchTransport([]) : watch;
  return show === 'watches' ? <WatchesSection bot={bot} transport={wt} /> : <LifeTab bot={bot} active transport={lt} />;
}
const theme = q.get('theme') === 'light' ? 'light' : 'dark';
document.body.style.background = theme === 'light' ? '#fff' : '#141414';
createRoot(document.getElementById('root')!).render(
  <div className="cockpit" data-theme={theme} style={{ width: 300, minHeight: 200, margin: 0, overflowX: 'hidden' }}><Page /></div>,
);
if (show === 'notebook' || show === 'know') {
  setTimeout(() => {
    const target = show === 'know' ? [...document.querySelectorAll('button')].find((b) => b.textContent === 'What I know about you' || b.textContent === '我對你的了解') : document.querySelector<HTMLElement>('.ck-life-rowbtn');
    target?.click();
  }, 300);
}
