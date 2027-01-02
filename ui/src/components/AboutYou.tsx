import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { errorMessage } from "../lib/api";
import { outside, PROFILE_MOST, type Profile } from "../lib/outside";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Skeleton } from "./ui/skeleton";

const words = t.outside.you;
const { number } = t.outside;

/** What the texts for web chats say about the person, on Connections (spec §8.7). */
export function AboutYou() {
  const headingId = useId();
  const profile = useQuery({ queryKey: ["profile"], queryFn: outside.profile });
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {words.heading}
      </h2>
      <p className="text-muted">{words.help}</p>
      {profile.isPending && <Skeleton className="mt-3 h-28" />}
      {profile.isError && (
        <p role="alert" className="mt-2 text-coral">
          {words.loadError}
        </p>
      )}
      {profile.data !== undefined && <Form profile={profile.data} />}
    </section>
  );
}

function Form({ profile }: { profile: Profile | null }) {
  const fieldId = useId();
  const countId = useId();
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState(profile?.text ?? "");
  /** What there was, for Undo, and what to say about it. */
  const [done, setDone] = useState<{ before: string | null; said: string } | null>(null);
  const save = useMutation({
    mutationFn: ({ text }: { text: string; undo: boolean }) => outside.saveProfile(text),
    onSuccess: ({ profile, before }, { text, undo }) => {
      queryClient.setQueryData(["profile"], profile);
      const now = profile?.text ?? "";
      setDraft(now);
      if (undo) return setDone({ before: null, said: words.undone });
      const said = !now ? words.removed : now === text.trim() ? words.saved : words.redacted;
      setDone({ before: before?.text ?? "", said });
    },
  });
  const count = [...draft].length;
  return (
    <form
      className="mt-3 max-w-2xl"
      onSubmit={(event) => {
        event.preventDefault();
        if (!save.isPending) save.mutate({ text: draft, undo: false });
      }}
    >
      <label htmlFor={fieldId} className="mb-1 block text-sm font-medium">
        {words.label}
      </label>
      <textarea
        id={fieldId}
        value={draft}
        rows={4}
        placeholder={words.placeholder}
        aria-describedby={countId}
        onChange={(event) => {
          setDraft(event.target.value);
          setDone(null);
        }}
        className="block w-full rounded-control border border-muted bg-surface px-3 py-2 text-ink placeholder:text-muted"
      />
      <p
        id={countId}
        className={count > PROFILE_MOST ? "text-sm text-coral" : "text-sm text-muted"}
      >
        {words.count(number(count), number(PROFILE_MOST))}
      </p>
      <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-2">
        <BusyButton type="submit" variant="secondary" busy={save.isPending}>
          {words.save}
        </BusyButton>
        <p role="status" className="empty:hidden">
          {done?.said}
        </p>
        {done && done.before !== null && (
          <Button
            variant="secondary"
            size="sm"
            onClick={() => !save.isPending && save.mutate({ text: done.before ?? "", undo: true })}
          >
            {words.undo}
          </Button>
        )}
      </div>
      {save.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(save.error, words.error)}
        </p>
      )}
    </form>
  );
}
