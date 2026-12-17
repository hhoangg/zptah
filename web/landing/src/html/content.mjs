// The facts the zptah OS landing shows, in one place: products, docs pages, release notes, the crew. Everything here is
// taken from the repository (README.md, docs/, the native release notes); keep it true when the app changes.

export const REPO = 'https://github.com/hhoangg/zptah';
export const RELEASES = `${REPO}/releases`;
export const LATEST = '0.3.8';
export const BREW = 'brew install --cask hhoangg/zptah/zptah';
export const doc = (p) => `${REPO}/blob/main/${p}`;

export const AGENTS = ['Claude Code', 'Codex', 'Cursor', 'Grok Build', 'OpenCode', 'Antigravity', 'Pi', 'omp', 'fx', 'Hermes Agent', 'Devin'];

/** The crew: id (also the demo Mono id suffix), name, felt color, prop, job and a few adoption-center facts. */
export const CREW = [
  { id: 'tess', name: 'Tess', color: 'teal', prop: 'a cursor', job: 'Points at the line that broke', likes: 'Clean diffs, short stand-ups', habit: 'Weekdays 9:00 - triage new issues', quirk: 'Taps the screen when a test is flaky' },
  { id: 'vio', name: 'Vio', color: 'purple', prop: 'a code tile', job: 'Reviews pull requests', likes: 'Tidy commits, typed code', habit: 'Every 2 hours - review open PRs', quirk: 'Reads the whole diff, even the lockfile' },
  { id: 'sunny', name: 'Sunny', color: 'yellow', prop: 'a wrench', job: 'Fixes the build', likes: 'Green CI, warm sandboxes', habit: 'On a new PR - run the checks in a sandbox', quirk: 'Hums while bumping dependencies' },
  { id: 'blu', name: 'Blu', color: 'blue', prop: 'a checklist', job: 'Keeps the task board', likes: 'Checkboxes, tickets with a goal', habit: 'Daily 18:00 - summarize today', quirk: 'Ticks boxes nobody asked it to tick' },
  { id: 'moss', name: 'Moss', color: 'green', prop: 'a coffee', job: 'Watches long sessions', likes: 'Quiet nights, long builds', habit: 'Nightly - check the playbook', quirk: 'Never sleeps, only "waits for input"' },
];

/** Product pages: id, title, sidebar label, felt illustration (or null), lede, bullets, and a small spec table. */
export const PRODUCTS = [
  {
    id: 'monos', card: 'Helpers with a memory that start work, watch it and ask you.', label: 'Monos', title: 'Monos: helpers with a memory', art: 'hero-working-laptop', artW: 360, artH: 360,
    lede: 'A Mono is an agent that works across your projects. It has a memory, a personality, a provider you pick, and sessions of its own. Ask it for something in plain words and it starts the work, keeps an eye on it, and tells you when a decision is yours.',
    points: [
      ['Habits', 'Scheduled tasks: hourly, daily, weekdays, weekly or every N hours. Shareable as YAML.'],
      ['Mono actions', 'One-click buttons for what you ask often, like "Review open PRs". Up to 12 per Mono, runnable from the desktop and the phone.'],
      ['Autonomy', 'Observe, Propose or Act, per Mono. Deletes and merges ask first, and every change is logged with who approved it.'],
      ['Task board and memory', 'A per-Mono board you can read and edit, and memory written as facts with a source and a confidence.'],
    ],
    table: [['Providers', 'Any agent you have signed in to'], ['Schedules', 'Hourly, daily, weekdays, weekly, every N hours'], ['Where you talk to it', 'Desktop, Agent Dock (macOS beta), zptah.app']],
  },
  {
    id: 'agents', card: 'Claude Code, Codex, Cursor and 8 more as tabs and splits.', label: 'Parallel agents', title: 'Every agent you use, side by side', art: 'feat-parallel-agents', artW: 720, artH: 480,
    lede: 'zptah does not sell tokens. It drives the coding CLIs you already have installed and signed in to. Sessions are tabs; drag one to an edge and two agents work next to each other.',
    points: [
      ['Tabs, splits, folders', 'Run many sessions at once, split panes, group them in folders and pin the ones you keep.'],
      ['Several accounts', 'More than one account per provider (Claude, Codex, Devin), with a usage and remaining-limit footer.'],
      ['Orchestration', 'A lead agent plans the work and dispatches worker sessions. Delegated sessions get a completion goal.'],
      ['Missing CLI? Hint.', 'Agents that are not installed are detected at startup and disabled with an install hint.'],
    ],
    table: null,
  },
  {
    id: 'worktrees', card: 'A git worktree per task, or a sandbox, a Codespace or a remote box.', label: 'Worktrees and sandboxes', title: 'A worktree for every task', art: 'feat-worktree-sandbox', artW: 720, artH: 480,
    lede: 'Parallel agents need separate desks. Each task can get its own git worktree, so agents never edit the same files as each other, or as you. Heavy work can move to a sandbox or the cloud.',
    points: [
      ['Worktree switcher', 'Create, switch and manage worktrees per project, from the composer or Settings > Projects.'],
      ['Cloud sessions', 'Run a session in a GitHub Codespace or a Docker Sandbox; Continue in cloud and Continue locally move it back and forth.'],
      ['Review before you ship', 'Diff view, per-turn change recordings, git graph and branch picker, and pull requests through gh.'],
      ['Remote machines', 'Run sessions on another Mac, Linux or Windows box over SSH with zptah-host. They keep running when you close the laptop.'],
    ],
    table: [['Local', 'Git worktree per task'], ['Cloud', 'GitHub Codespaces, Docker Sandboxes'], ['Remote', 'Any SSH machine with zptah-host']],
  },
  {
    id: 'phone', card: 'Approve commands and talk to Monos from your phone.', label: 'Phone approvals', title: 'Approve from your phone', art: 'feat-phone-approvals', artW: 720, artH: 480,
    lede: 'Pair zptah.app once and your sessions follow you. An agent that wants to run a command, or a Mono that needs a yes, shows up as a card on your phone. The channel is end-to-end encrypted after pairing.',
    points: [
      ['Install it like an app', 'Add zptah.app to the home screen. Web push reaches the installed app, Mono chats included.'],
      ['Opt-in permissions', 'Remote git push, cloud start and tool approvals are separate permissions you turn on.'],
      ['Mono chats on the go', 'Talk to your Monos, run their actions and set up their browser from the phone.'],
      ['Passkeys', 'Sign in to the web app with a passkey. No password to leak.'],
    ],
    table: null,
  },
  {
    id: 'browser', card: 'A Mono works in a real browser and asks before risky steps.', label: 'Browser automation', title: 'A Mono can use your browser', art: 'feat-browser-automation', artW: 720, artH: 480,
    lede: 'Through the zptah Browser extension and the ardia command, a Mono works in a real browser profile with your logged-in sessions. It reads pages, fills forms and clicks, and it stops to ask before anything risky.',
    points: [
      ['Asks before risk', 'Payments, sending, deleting and credentials always ask for your approval, in English and Vietnamese.'],
      ['Stop means stop', 'Stop in the conversation takes the browser back at once.'],
      ['site_read', 'Structured reads of public reference sites and account pages without scraping by hand.'],
      ['Trust levels', 'From read-only up to Full auto, chosen per Mono.'],
    ],
    table: null,
  },
  {
    id: 'workflows', card: 'Graphs of steps on a schedule or an inbox trigger.', label: 'Workflows and habits', title: 'Workflows that run while you sleep', art: 'hero-thinking', artW: 360, artH: 360,
    lede: 'A workflow is a graph of steps: a session, a shell command, ask a Mono, a condition, for-each and loops. It runs on a schedule, by hand, or when something lands in your inbox, and you watch it as a live run graph.',
    points: [
      ['Inbox triggers', 'GitHub, GitLab, Linear, Jira, ClickUp and Azure DevOps. A new PR, issue or ticket can start a run.'],
      ['YAML in, YAML out', 'Export a workflow as YAML. An imported file is shown for review before it runs.'],
      ['Playbooks', 'Per-Mono playbooks and an opt-in nightly check.'],
      ['Visuals', 'Agents publish charts, diagrams and calculators into the chat with /visualize, rendered natively.'],
    ],
    table: null,
  },
  {
    id: 'selfhost', card: 'MIT, native Rust, a web companion you can host yourself.', label: 'Open source and self-host', title: 'Yours to read, run and host', art: 'feat-open-source-self-host', artW: 720, artH: 480,
    lede: 'zptah is MIT licensed. The desktop app is native Rust and GPUI. The web companion is a Cloudflare Worker you can deploy on your own domain, and zptah-host runs on any machine you can reach over SSH.',
    points: [
      ['Native, not a WebView', 'Rust and GPUI for macOS, Linux and Windows. Signed auto-updates.'],
      ['Own the relay', 'Deploy the web companion yourself; passkeys bind to your own origin.'],
      ['Bring your own agents', 'No token resale and no middleman: zptah talks to the CLIs on your machine.'],
      ['Build from source', 'Node 22+ and stable Rust. npm run native:dev starts a development build with its own data.'],
    ],
    table: [['License', 'MIT'], ['Desktop', 'Rust + GPUI'], ['Web companion', 'Cloudflare Worker + PWA'], ['Remote', 'zptah-host over SSH']],
  },
];

/** Docs pages, summarized; each links to the full page in the repository. */
export const DOCS = [
  {
    id: 'quick-start', group: 'Get started', title: 'Quick start', src: 'README.md',
    sections: [
      ['Install', `On a Mac with Apple silicon, run <code>brew install --cask hhoangg/zptah/zptah</code> or download the .zip from GitHub Releases. Linux gets an AppImage, .deb or .rpm; Windows an installer.`],
      ['Sign in to an agent', 'zptah drives agents you already use. Install and sign in to at least one (Claude Code, Codex, Cursor, ...) before the first session. Missing CLIs show an install hint.'],
      ['Open a project', 'Add a folder to the project rail. Each message in the composer goes to the session in the current tab.'],
      ['Coming from Monoptah?', 'Settings > Advanced > Import from Monoptah copies your conversations, settings, saved sign-ins, Monos and files. Quit Monoptah first; it keeps its own copy.'],
    ],
  },
  {
    id: 'providers', group: 'Get started', title: 'Providers', src: 'docs/providers.md',
    sections: [
      ['Supported agents', 'Claude Code, Codex, Cursor, Grok Build, OpenCode, Antigravity, Pi, omp, fx, Hermes Agent and Devin.'],
      ['Accounts', 'Claude, Codex and Devin can have several accounts. The footer shows usage and the limit left.'],
      ['Skills and MCP', 'MCP servers and skills are managed in Settings. Slash commands are listed from disk and refresh when they change.'],
    ],
  },
  {
    id: 'monos', group: 'Monos', title: 'Monos, actions and autonomy', src: 'docs/native/mono-actions.md',
    sections: [
      ['Mono actions', 'Up to 12 one-click actions per Mono. A prompt template can use {{date}}, {{time}} and {{mono}}.'],
      ['Autonomy levels', 'Observe refuses changes and reports. Propose opens an approval card and runs only when you approve. Act runs it, the default.'],
      ['Habits', 'Scheduled tasks, hourly to weekly, shareable as YAML.'],
    ],
  },
  {
    id: 'remote', group: 'Run anywhere', title: 'Remote machines', src: 'docs/remote-access.md',
    sections: [
      ['Connect over SSH', 'Settings > Remote > Add machine. zptah installs zptah-host, verifies its checksum, pairs this desktop and opens a private SSH forward.'],
      ['Sessions keep running', 'The host owns the agent processes. Closing the desktop or losing the tunnel does not stop a host session.'],
      ['What works remotely', 'Explorer, editor, Changes, git graph, pull requests, attachments and Plan mode. Terminals and @-mentions are local only for now.'],
    ],
  },
  {
    id: 'cloud', group: 'Run anywhere', title: 'Cloud workspaces', src: 'docs/native/cloud-workspaces.md',
    sections: [
      ['Codespaces and Docker Sandboxes', 'Start a session in the cloud, or move one there with Continue in cloud.'],
      ['Setup kits and auto-stop', 'Prepare the workspace once; idle workspaces stop by themselves. A footer chip stops or deletes them.'],
    ],
  },
  {
    id: 'web', group: 'Run anywhere', title: 'Web companion', src: 'web/README.md',
    sections: [
      ['Pair', 'Settings > Devices on the desktop. The browser at zptah.app then reaches your sessions over an end-to-end encrypted channel.'],
      ['Permissions', 'Remote git push, cloud start and tool approvals are separate opt-in permissions.'],
    ],
  },
  {
    id: 'build', group: 'Contribute', title: 'Build from source', src: 'docs/building.md',
    sections: [
      ['Prerequisites', 'Node.js 22+ and a stable Rust toolchain, plus Xcode on macOS.'],
      ['Commands', '<code>npm run native:dev</code> launches with a separate development database; <code>npm run native:build</code> makes an optimized build.'],
      ['Contributing', 'Read CONTRIBUTING.md first. Commits follow a type(scope): summary convention.'],
    ],
  },
];

/** Release notes, from the native-v* releases on GitHub. */
export const CHANGELOG = [
  { v: '0.3.8', date: '2026-12-15', feat: ['One-click Mono actions, runnable from desktop and PWA', 'Per-Mono playbooks and an opt-in nightly check', 'A log of what each Mono changes and who approved it', 'Per-Mono autonomy; deletes and merges ask first', 'Monos can search their past conversations', 'A per-Mono task board you can see and edit'], fix: [] },
  { v: '0.3.7', date: '2026-12-14', feat: ['Site adapters settings and ten public site reads', 'Context measured against the compact window, plus Compact now', "Set up a Mono's browser and Full access from the phone", 'Slash commands listed from disk, refreshed on change', 'New Projects, Advanced, Editor and terminal settings pages'], fix: [] },
  { v: '0.3.6', date: '2026-12-07', feat: ['Manage cloud settings from the PWA, without secrets', 'Cloud sessions reconnect when the network returns'], fix: ["The Mono panel opens on the dock's display", "Add to chat works in the Chief's chat", 'Archive and delete cloud sessions without waking the instance'] },
  { v: '0.3.5', date: '2026-12-05', feat: ['Agent Dock (macOS, beta): Mono seats on the screen edge', 'Lower CPU use while a window is idle', 'Per-project git identity'], fix: ['Retry a failed Mono message after an account or model change', 'Keep the web transcript pinned to the end'] },
  { v: '0.3.4', date: '2026-12-02', feat: ["Set up a Mono's browser from the web behind a passkey", 'A Mono hears when a session it started waits for input', 'Start sessions on your other desktops', 'Delegated sessions get a completion goal'], fix: [] },
  { v: '0.3.0', date: '2026-11-26', feat: ['Connect to the zptah Browser extension from the Chrome Web Store', 'Privacy policy linked from sign-in and settings'], fix: ['Every Mermaid diagram type renders in chat'] },
  { v: '0.2.0', date: '2026-11-26', feat: ['The zptah Browser extension replaces the Playwright MCP backend', 'One viewer for diagrams, visual.flow and Mermaid', 'Hardened runtime for macOS release builds', 'Markdown, visuals and Mermaid on the web companion'], fix: [] },
  { v: '0.1.1', date: '2026-11-25', feat: [], fix: ['Unpair succeeds when the server says the token is dead'] },
];
