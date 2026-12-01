# Desktop peers

Desktop peers let one of your desktops (the **primary**) see what another desktop of yours
(the **executor**) is doing and, if you allow it, send commands to the executor's Monos. The
primary's Chief reads the other desktop's Monos and sessions next to its own, and every command
it proposes is shown as a card that needs your Send. Both desktops must be paired with the same
web account. Messages go end to end encrypted through the relay, which sees only that the two
desktops are connected.

Desktop peers are off by default, on both desktops.

## Link two desktops

1. On the executor, open **Settings -> Connections -> Desktop peers** and turn on **Allow another
   desktop of mine to read status**. Pair the executor with the web app first.
2. In the web app, open the executor's page and choose **Allow another desktop to read this
   one**, then pick the primary. Confirm with your passkey. The web app shows a one-time claim
   ticket, valid for 10 minutes.
3. On the primary, open **Settings -> Chief -> Desktops -> Link a desktop** and paste the ticket.
4. On the executor, **Waiting for your confirmation** lists the primary with its name and key
   fingerprint. Compare the fingerprint with the one on the primary, pick the permission and
   confirm.

The permission is **Read-only** (the primary sees Monos, projects and sessions you selected) or
**Control**. A command also needs **Accept commands from peers** on the executor and **Accept
commands from this desktop** on that peer, both off by default.

## What is shared

Only the Monos and projects you select for that peer: names, status (`idle`, `busy`,
`unavailable`) and session rows. Never files, terminals or conversation text. The primary treats
everything from the other desktop as untrusted data, and a command it sends is checked again on
the executor (permission, switches, a rate limit of 20 per 10 minutes).

## Revoke

Revoke on the executor (**Linked desktops -> Revoke**), in the web app, or **Unlink** on the
primary (Settings -> Chief -> Desktops). A revoke disconnects at once and cancels the commands
that were not delivered yet. A desktop revoked on the executor is not offered for confirmation
again until you choose **Allow again**. Linking the same pair again replaces the old link and
closes its connection first.

See [web app security](../../web/docs/security.md) (Desktop peers) for the threat model.
