// F-75: create a Mono, made in one go as a messaging app makes a contact: its look picked here (name, one of 10
// mascots, one of 9 colours), then Create runs `mono.create` and `mono.update` with that look and opens the
// chat. Control devices only and only when the desktop advertises `monoTools`: the caller (MonoHome) does not
// mount it otherwise. When the desktop offers browser setup (`monoBrowserSetup`), "Use the browser" adds a step after Create
// that chooses a profile and turns the browser on with a passkey (MonoBrowserSetup.tsx).
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { catalogKey, useCatalog, useLinkMutation } from "@/data";
import { cn } from "@/lib/utils";
import { isRemoteProject } from "@/features/sessions/folders";
import { useCapability } from "@/version";
import { Button } from "@/ui/button";
import { Checkbox } from "@/ui/Checkbox";
import { Icon } from "@/ui/Icon";
import { Input } from "@/ui/input";
import { Notice } from "@/ui/Notice";
import { ResponsiveOverlay } from "@/ui/ResponsiveOverlay";
import { MONO_MASCOT_NAMES, MONO_NAME_MAX, MONO_SWATCHES, MONO_SWATCH_NAMES, randomLook } from "./monoLook";
import { BrowserEnableStep, useMonoBrowserAvailable } from "./MonoBrowserSetup";
import { MonoMascot } from "./MonoMascot";
import { RadioGroup, radioTabIndex } from "./RadioGroup";

export function CreateMonoDialog({ desktopId, open, onOpenChange }: { desktopId: string; open: boolean; onOpenChange: (open: boolean) => void }) {
  // A bottom sheet below 640px, a dialog from 640px.
  return (
    <ResponsiveOverlay open={open} onOpenChange={onOpenChange} title="New Mono">
      {/* Mounted only while open, so every opening starts from a fresh look. */}
      {open ? <Form desktopId={desktopId} onClose={() => onOpenChange(false)} /> : null}
    </ResponsiveOverlay>
  );
}

function Form({ desktopId, onClose }: { desktopId: string; onClose: () => void }) {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const create = useLinkMutation("mono.create");
  const update = useLinkMutation("mono.update");
  const [name, setName] = useState("");
  const [look, setLook] = useState(() => randomLook());
  const [error, setError] = useState<string | null>(null);
  // A Mono may be made without a project: the desktop lists a projectless Mono under every project's rail, where its
  // settings add one. A browser the desktop shows no project to (its selection is empty or has only remote projects) has
  // nothing to tick, so Create must not wait for a project. The first project is still preselected as the common case.
  // Only local projects are offered: the desktop refuses to add a remote-machine project to a Mono from the web, and a
  // project removed since the list loaded drops out of the choice, so a retry never resends one the desktop would refuse.
  const catalogProjects = useCatalog().data?.projects;
  const projects = catalogProjects?.filter((project) => !isRemoteProject(project.id));
  const [picked, setPicked] = useState<readonly string[] | null>(null);
  const chosen = picked ? picked.filter((id) => projects?.some((project) => project.id === id)) : projects?.[0] ? [projects[0].id] : [];
  // A create that went through but whose update did not: Create then retries only the update.
  const created = useRef<string | null>(null);
  // The projects of this Mono already added, so a retry does not add one twice.
  const added = useRef<Set<string>>(new Set());
  const busy = create.isPending || update.isPending;
  const ready = name.trim().length > 0 && !busy;
  const browserAvailable = useMonoBrowserAvailable();
  const browserSetup = useCapability("monoBrowserSetup");
  const offerBrowser = browserAvailable && browserSetup;
  const [useBrowser, setUseBrowser] = useState(false);
  // The Mono made with "Use the browser" ticked: the dialog then shows the browser step for it.
  const [browserFor, setBrowserFor] = useState<string | null>(null);
  const openChat = (monoId: string) => {
    onClose();
    void navigate({ to: "/d/$desktopId/monos/$monoId", params: { desktopId, monoId } });
  };

  const submit = async () => {
    if (!ready) return;
    setError(null);
    try {
      const monoId = created.current ?? (await create.mutateAsync({})).monoId;
      created.current = monoId;
      // A retry after a partial save only does what is left: it skips projects already added, and takes off one that was
      // added and then unticked. The look goes with the first call, which always runs.
      const toAdd = chosen.filter((id) => !added.current.has(id));
      const toRemove = [...added.current].filter((id) => !chosen.includes(id));
      const [first, ...rest] = toAdd;
      await update.mutateAsync({ monoId, name: name.trim(), mascot: look.mascot, color: look.color, ...(first ? { addProject: first } : {}) });
      if (first) added.current.add(first);
      for (const projectId of rest) {
        await update.mutateAsync({ monoId, addProject: projectId });
        added.current.add(projectId);
      }
      for (const projectId of toRemove) {
        await update.mutateAsync({ monoId, removeProject: projectId });
        added.current.delete(projectId);
      }
      await queryClient.invalidateQueries({ queryKey: catalogKey(desktopId) });
      if (offerBrowser && useBrowser) {
        setBrowserFor(monoId);
        return;
      }
      openChat(monoId);
    } catch (failure) {
      void queryClient.invalidateQueries({ queryKey: catalogKey(desktopId) });
      setError(failure instanceof Error && failure.message ? failure.message : "Could not create a Mono.");
    }
  };

  if (browserFor) return <BrowserEnableStep desktopId={desktopId} monoId={browserFor} onDone={() => openChat(browserFor)} />;

  return (
    <form
      className="flex flex-col gap-4"
      data-testid="create-mono"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <div className="flex justify-center">
        <MonoMascot monoId="new" mascot={look.mascot} color={look.color} size={96} />
      </div>
      <Input aria-label="Name" value={name} maxLength={MONO_NAME_MAX} placeholder="Name your Mono" autoFocus disabled={busy} onChange={(event) => setName(event.target.value)} />
      <RadioGroup aria-label="Mascot" className="grid grid-cols-5 gap-2">
        {MONO_MASCOT_NAMES.map((option, index) => (
          <button
            key={option}
            type="button"
            role="radio"
            aria-checked={option === look.mascot}
            aria-label={option}
            tabIndex={radioTabIndex(option === look.mascot, index, MONO_MASCOT_NAMES.includes(look.mascot))}
            disabled={busy}
            onClick={() => setLook({ ...look, mascot: option })}
            className={cn("grid aspect-square place-items-center rounded-card border-2 border-transparent hover:bg-selection", option === look.mascot && "border-[var(--accent-color)]")}
          >
            <MonoMascot monoId="new" mascot={option} color={look.color} size={36} />
          </button>
        ))}
      </RadioGroup>
      <RadioGroup aria-label="Color" className="flex flex-wrap justify-center gap-2">
        {MONO_SWATCHES.map((swatch, index) => {
          const selected = swatch === look.color;
          return (
            <button
              key={swatch}
              type="button"
              role="radio"
              aria-checked={selected}
              aria-label={MONO_SWATCH_NAMES[swatch]}
              title={MONO_SWATCH_NAMES[swatch]}
              tabIndex={radioTabIndex(selected, index, (MONO_SWATCHES as readonly string[]).includes(look.color))}
              disabled={busy}
              onClick={() => setLook({ ...look, color: swatch })}
              className="grid size-11 place-items-center rounded-pill border-2 border-transparent pointer-fine:size-9"
              style={selected ? { borderColor: swatch } : undefined}
            >
              <span className="grid size-7 place-items-center rounded-pill text-inverse" style={{ background: swatch }}>
                {selected ? <Icon name="check" size={14} /> : null}
              </span>
            </button>
          );
        })}
      </RadioGroup>
      <fieldset className="flex flex-col gap-1" aria-label="Projects" data-testid="create-mono-projects">
        <legend className="px-1 text-meta text-muted-text">Projects it works in</legend>
        {projects && projects.length === 0 ? (
          <p className="px-1 text-small text-muted-text">This browser sees no projects, so the Mono starts without one. Share projects with this browser in Settings, or assign one on the desktop later.</p>
        ) : (
          (projects ?? []).map((project) => (
            <Checkbox
              key={project.id}
              label={<span className="truncate text-row">{project.name}</span>}
              checked={chosen.includes(project.id)}
              disabled={busy}
              className="rounded-row px-2 hover:bg-selection"
              onChange={(event) => setPicked(event.target.checked ? [...chosen, project.id] : chosen.filter((id) => id !== project.id))}
            />
          ))
        )}
      </fieldset>
      {offerBrowser ? <Checkbox label="Use the browser" checked={useBrowser} disabled={busy} onChange={(event) => setUseBrowser(event.target.checked)} className="min-h-9" /> : null}
      {error ? <Notice variant="error">{error}</Notice> : null}
      <div className="flex flex-col-reverse gap-2 min-[40rem]:flex-row min-[40rem]:justify-end">
        <Button type="button" variant="ghost" disabled={busy} onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" disabled={!ready} aria-busy={busy}>
          Create
        </Button>
      </div>
    </form>
  );
}
