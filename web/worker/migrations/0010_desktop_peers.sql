-- 0010_desktop_peers: a primary desktop reads an executor desktop of the same account through the executor's relay
-- room (multi-desktop Chief). `desktop_peers` is the server mirror of one (primary, executor) link, modelled on
-- `device_grants`: the executor desktop is the authority for `confirmed` and `permission`. `peer_tokens` holds the
-- scope-less bearer token the primary uses on `/relay/peer/:executorId`; only its SHA-256 is stored. The claim ticket
-- (only its SHA-256 is stored, 10 minute life, single use) is how the primary exchanges the link for its token.
-- Revoking a peer, unpairing a desktop or deleting one revokes the tokens in the same batch (a foreign key cascade
-- only deletes, it does not revoke). Forward-only.

CREATE TABLE `desktop_peers` (
  `id` text PRIMARY KEY NOT NULL,
  `user_id` text NOT NULL,
  `primary_desktop_id` text NOT NULL,
  `executor_desktop_id` text NOT NULL,
  `state` text DEFAULT 'pending' NOT NULL,
  `permission` text,
  `requested_permission` text,
  `confirmed_at` integer,
  `created_at` integer NOT NULL,
  `updated_at` integer NOT NULL,
  `revoked_at` integer,
  `claim_hash` text,
  `claim_expires_at` integer,
  `claim_used_at` integer,
  FOREIGN KEY (`user_id`) REFERENCES `users`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`primary_desktop_id`) REFERENCES `desktops`(`id`) ON UPDATE no action ON DELETE cascade,
  FOREIGN KEY (`executor_desktop_id`) REFERENCES `desktops`(`id`) ON UPDATE no action ON DELETE cascade,
  CONSTRAINT "desktop_peers_state_check" CHECK(state IN ('pending', 'confirmed', 'revoked')),
  CONSTRAINT "desktop_peers_permission_check" CHECK(permission IS NULL OR permission IN ('read', 'control')),
  CONSTRAINT "desktop_peers_distinct_check" CHECK(primary_desktop_id != executor_desktop_id)
);

CREATE UNIQUE INDEX `desktop_peers_pair_unique` ON `desktop_peers` (`primary_desktop_id`, `executor_desktop_id`);
CREATE INDEX `desktop_peers_executor_idx` ON `desktop_peers` (`executor_desktop_id`);
CREATE INDEX `desktop_peers_user_idx` ON `desktop_peers` (`user_id`);

CREATE TABLE `peer_tokens` (
  `id` text PRIMARY KEY NOT NULL,
  `peer_id` text NOT NULL,
  `token_hash` text NOT NULL,
  `created_at` integer NOT NULL,
  `last_used_at` integer,
  `revoked_at` integer,
  FOREIGN KEY (`peer_id`) REFERENCES `desktop_peers`(`id`) ON UPDATE no action ON DELETE cascade
);

CREATE UNIQUE INDEX `peer_tokens_token_hash_unique` ON `peer_tokens` (`token_hash`);
CREATE INDEX `peer_tokens_peer_id_idx` ON `peer_tokens` (`peer_id`);
