/**
 * Phone API v1 (types only, plain TypeScript, no DOM). The server is `potato/phone` in the Rust app; the wire format
 * is written down in `docs/PHONE-API.md`. The web app (`packages/app/phone`) and a later native or Capacitor app speak
 * the same JSON. Auth is the device token: `Authorization: Bearer <token>` on every call but `health`, `hello`, `pair`.
 */

export const PHONE_API_VERSION = 1;

export type PhoneCap = 'watch' | 'type' | 'answer' | 'control';

export interface PhoneError {
  error: string;
  message: string;
}

/** POST /api/v1/hello: `proof` = hex HMAC-SHA256(key, "potato-phone-hello|" + nonce). */
export interface PhoneHelloRequest {
  kind: 'pair' | 'device';
  nonce: string;
  deviceId?: string;
}
export interface PhoneHelloResponse {
  proof: string;
  pcName: string;
}

export interface PhonePairRequest {
  code: string;
  deviceName: string;
}
export interface PhonePairResponse {
  deviceId: string;
  token: string;
  pcName: string;
  candidates: string[];
}

export interface PhoneMe {
  deviceId: string;
  name: string;
  pcName: string;
  caps: PhoneCap[];
  groups: boolean;
  paused: boolean;
  candidates: string[];
}

export type PhoneBotState = 'working' | 'needs_you' | 'idle' | 'offline' | 'problem';

export interface PhoneBot {
  id: string;
  name: string;
  state: PhoneBotState;
  stateText: string;
  lastLine: string | null;
  lastAt: number | null;
  unread: number;
  openCards: number;
  typing: boolean;
}

export interface PhoneRoomSummary {
  id: string;
  name: string;
  bots: string[];
  lastMs: number;
  unread: number;
  typing: string[];
}

export interface PhoneBotList {
  rev: number;
  paused: boolean;
  bots: PhoneBot[];
  rooms: PhoneRoomSummary[];
}

export interface PhoneMessage {
  id: string;
  at: number;
  from: { kind: 'you' | 'bot' | 'person' | 'note'; name?: string };
  kind: 'text' | 'helper_card' | 'helper_result' | 'note' | 'decision_card' | 'decision_result';
  text: string;
  queued?: true;
  requestId?: string;
  file?: { id: string; name: string; kind: string; size: number };
  card?: { kind: 'approval' | 'question'; why: string; choices: string[]; keepGoing?: true; connector?: string; login?: string; answer?: string };
}

export interface PhoneCard {
  id: string;
  kind: 'approval' | 'question';
  action: string;
  why: string;
  choices: string[];
  createdMs: number;
  keepGoing: string | null;
  connector: string | null;
  login: string | null;
  mcpAdd: { name: string; url: string } | null;
  canAlwaysAllow: boolean;
}

export interface PhoneWorkStep {
  id: string;
  tool: string;
  status: 'running' | 'done' | 'error' | 'retry';
  startedMs: number;
  endedMs: number | null;
  detail?: string;
  why?: string;
}

export interface PhoneWorkRun {
  startedMs: number;
  steps: PhoneWorkStep[];
  failed: boolean;
  endedMs: number | null;
  continues?: true;
}

export interface PhoneJob {
  goal: string;
  step: string;
  startedMs: number;
  spendNano: number;
  state: string;
}

export interface PhoneBotDetail {
  rev: number;
  bot: PhoneBot;
  messages: PhoneMessage[];
  cards: PhoneCard[];
  job: PhoneJob | null;
  work: PhoneWorkRun | null;
  typing: boolean;
}

export interface PhoneSendRequest {
  text: string;
  files?: { name: string; kind: 'image'; data: string }[];
}
export interface PhoneSendResponse {
  id: string;
  delivered: boolean;
  state: string;
}

/** Card answers: approval `allow_once` | `allow_job` | `deny`; question the choice number as a string. */
export interface PhoneAnswerRequest {
  answer: string;
}

export interface PhoneChanges {
  rev: number;
}

/** WebSocket /api/v1/ws, subprotocols `pm.v1` and `pm-bearer.<token>`: text frames of these. */
export type PhoneSocketMessage = { type: 'changed'; rev: number } | { type: 'signed_out' };


// ---- life-base: Life notebooks, phone wake-ups (wire types shared by the PC screens and the phone page) ------------
// Contract: the Life contract note. Rust: potato/life/mod.rs, potato/watch/mod.rs. Routes: docs/PHONE-API.md.
// life-core owns the Life types, wake-core the Watch types.

export interface LifeTodo {
  id: string;
  text: string;
  /** YYYY-MM-DD */
  due?: string;
  done: boolean;
  source: string;
  /** True when the bot guessed it (shown marked). */
  guess: boolean;
  link?: string;
}
export interface LifePerson {
  id: string;
  name: string;
  note: string;
  waitingFor?: string;
}
export interface LifeDate {
  id: string;
  date: string;
  text: string;
  source: string;
}
export interface LifeNote {
  id: string;
  at: string;
  text: string;
  source: string;
  guess: boolean;
}
export interface LifeSource {
  id: string;
  kind: 'app' | 'site' | 'folder';
  value: string;
  label: string;
}
export interface LifeRule {
  id: string;
  text: string;
}
export interface LifeNotebook {
  id: string;
  title: string;
  summary: string;
  status: 'active' | 'archived';
  updatedAt: number;
  todos: LifeTodo[];
  people: LifePerson[];
  dates: LifeDate[];
  notes: LifeNote[];
  sources: LifeSource[];
  rules: LifeRule[];
}
export interface LifeSummary {
  id: string;
  title: string;
  summary: string;
  status: 'active' | 'archived';
  updatedAt: number;
  openTodos: number;
  nextDue?: string;
}
export type LifeSection = 'todos' | 'people' | 'dates' | 'notes' | 'sources' | 'rules';
export interface LifeOp {
  op: 'set_summary' | 'set_title' | 'add' | 'edit' | 'remove' | 'set_done' | 'archive' | 'restore';
  section?: LifeSection;
  id?: string;
  fields?: Record<string, unknown>;
}
/** A dated hint, never proof. */
export interface LifeFact {
  id: string;
  text: string;
  kind: 'school' | 'city' | 'work' | 'other';
  source: string;
  savedAt: number;
}
/** Saved only after the owner said yes to that address. */
export interface LifeAppSite {
  app: string;
  label: string;
  site: string;
  confirmedAt: number;
}

/** GET /bots/:id/life -> `{ notebooks }` (needs `watch`); GET /bots/:id/life/:nb -> LifeNotebook. */
export interface PhoneLifeList {
  notebooks: LifeSummary[];
}
/** POST /bots/:id/life/:nb/ops (needs `type`) and POST .../undo (needs `type`) answer the notebook as it is now. */
export type PhoneLifeOpRequest = LifeOp;

/** One phone notification, as the Android app sends it. */
export interface PhoneEvent {
  id: string;
  package: string;
  appName: string;
  title?: string;
  text?: string;
  postedAt: number;
  hidden: boolean;
  category?: string;
  channelId?: string;
  catchUp: boolean;
}
export interface Watch {
  id: string;
  bot: string;
  /** Empty when the watch was set up in chat: the phone finds the app by `appName` and saves its package. Never fires while empty. */
  package: string;
  appName: string;
  notebook?: string;
  keywords: string[];
  /** What an older watch was set up with: it guides the look, and the bot always asks first. Empty in new ones. */
  job: string;
  /** The owner's standing orders, word for word. Empty: the bot only dismisses or asks. Otherwise it starts on them without asking. */
  orders?: string;
  /** A group instead of one bot (`bot` is then empty). */
  room?: string;
  roomName?: string;
  /** Looks per day, 1..50. Default 20. */
  maxPerDay: number;
  quietFrom?: string;
  quietTo?: string;
  enabled: boolean;
  /** Today's looks, and how they ended. */
  wokeToday: number;
  dismissedToday?: number;
  askedToday?: number;
  workedToday?: number;
  /** Nobody can look: the bot or the group is gone, or no bot in the group may. */
  nobody?: boolean;
  /** The bot has used its looks for today, all its watches together. */
  botLimit?: boolean;
  lastWokeAt?: number;
  lastSeenAt?: number;
}
/** GET /watches (needs `watch`): `packages` is the list of apps the phone may read. */
export interface PhoneWatchList {
  watches: Watch[];
  packages: string[];
}
/** `card.wake` on a question card a notification started. Its choices are always Yes, No, Other, Dismiss (in English; translate them). */
export interface WakeCardView {
  app: string;
  /** The to-do that is kept when the owner presses No. */
  todo: string;
  /** The notebook's title. */
  notebook?: string;
}
/** POST /events (needs `type`): at most 20 events, text cut to 1000 characters. */
export interface PhoneEventsRequest {
  events: PhoneEvent[];
}
/** Ids the PC is done with. An id that is missing here must be kept and sent again later (the bots are paused). */
export interface PhoneEventsResponse {
  accepted: string[];
}

/** `GET /today` (ability `watch`): the Today desk. `me.today` says whether the PC has it on. */
export interface PhoneTopic {
  /** A helper's card has `bot`; a team's has `team`. */
  bot?: string;
  team?: string;
  name: string;
  area: string;
  line: string | null;
  need: number;
  live: number;
  quiet: boolean;
  at: number;
}
export interface PhoneToday {
  day: string;
  rev: number;
  topics: PhoneTopic[];
  done: { bot: string; name: string; text: string; at: number }[];
  /** Keys plus counts and owner-chosen names only (the phone words them: `today.l.<k>`) (never card or chat text). Today's after 19:00, else yesterday's. */
  close: { day: string; lines: { k: string; a: Record<string, string | number> }[]; summary: string | null } | null;
}
