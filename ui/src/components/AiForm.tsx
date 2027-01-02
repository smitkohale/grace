import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Check, Copy } from "lucide-react";
import { type FormEvent, useId, useState } from "react";
import { type AiModel, type AiPreset, type Ais, api, errorMessage, type SetUpAi } from "../lib/api";
import { copyText } from "../lib/copy";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";

const FIELD = "mt-1 block w-full rounded-control border border-muted bg-surface px-3 py-2 text-ink";

/** An address to open in a browser, with a button that copies it. */
export function Address({ url }: { url: string }) {
  const copy = useMutation({ mutationFn: () => copyText(url) });
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <span className="font-mono text-xs break-all">{url.replace("https://", "")}</span>
      <Button variant="secondary" size="sm" onClick={() => copy.mutate()}>
        {copy.isSuccess ? <Check aria-hidden="true" /> : <Copy aria-hidden="true" />}
        {copy.isSuccess ? t.ais.copied : t.ais.copy}
      </Button>
    </span>
  );
}

const size = (model: AiModel) =>
  model.bytes && !model.cloud ? ` (${(model.bytes / 1e9).toFixed(1)} GB)` : "";

/** The models as a list, or one typed in when there are none to pick from. */
function PickModel({
  models,
  model,
  onPick,
}: {
  models: AiModel[];
  model: string;
  onPick: (model: string) => void;
}) {
  const id = useId();
  return (
    <div className="text-sm">
      <label htmlFor={id}>{t.ais.model}</label>
      {models.length === 0 ? (
        <input
          id={id}
          className={FIELD}
          value={model}
          onChange={(event) => onPick(event.target.value)}
        />
      ) : (
        <select
          id={id}
          className={FIELD}
          value={model}
          onChange={(event) => onPick(event.target.value)}
        >
          <option value="">{t.ais.pickModel}</option>
          {models.map((one) => (
            <option key={one.id} value={one.id}>
              {one.id}
              {size(one)}
              {one.cloud && t.ais.cloudModel}
            </option>
          ))}
        </select>
      )}
      {models.some((one) => one.cloud) && <p className="mt-1 text-muted">{t.ais.cloudMeans}</p>}
    </div>
  );
}

function useSave(id: string, onDone: () => void) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (filled: Parameters<typeof api.saveAi>[1]) => api.saveAi(id, filled),
    onSuccess: (ais) => {
      queryClient.setQueryData<Ais>(["ais"], ais);
      onDone();
    },
  });
}

function Problem({ error }: { error: Error | null }) {
  if (!error) return null;
  return (
    <p role="alert" className="text-coral">
      {errorMessage(error, t.ais.error)}
    </p>
  );
}

/** Ollama, on this computer: pick one of its models. */
export function OllamaForm({ ais, onDone }: { ais: Ais; onDone: () => void }) {
  const queryClient = useQueryClient();
  const [model, setModel] = useState(ais.set_up.find((ai) => ai.id === "ollama")?.model ?? "");
  const save = useSave("ollama", onDone);
  const look = useMutation({
    mutationFn: api.ais,
    onSuccess: (next) => queryClient.setQueryData<Ais>(["ais"], next),
  });
  if (!ais.ollama?.length) {
    return (
      <div className="space-y-3">
        <p>{ais.ollama ? t.ais.noModels : t.ais.noOllama}</p>
        <Address url={ais.ollama ? "https://ollama.com/library" : "https://ollama.com/download"} />
        <div>
          <BusyButton variant="secondary" busy={look.isPending} onClick={() => look.mutate()}>
            {t.ais.lookAgain}
          </BusyButton>
        </div>
      </div>
    );
  }
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!save.isPending) save.mutate({ model });
      }}
    >
      <PickModel models={ais.ollama} model={model} onPick={setModel} />
      <Problem error={save.error} />
      <BusyButton type="submit" busy={save.isPending} disabled={!model}>
        {t.ais.use}
      </BusyButton>
    </form>
  );
}

/** An AI elsewhere: check the key, pick a model, save. */
export function KeyForm({
  presets,
  other = true,
  saved,
  onDone,
}: {
  presets: AiPreset[];
  /** Whether it can be one by its address. Grace keeps one of those. */
  other?: boolean;
  /** The one to change. */
  saved?: SetUpAi;
  onDone: () => void;
}) {
  const keyHelp = useId();
  const [id, setId] = useState(saved?.id ?? presets[0]?.id ?? "other");
  const [address, setAddress] = useState(saved?.address ?? "");
  const [key, setKey] = useState("");
  const [model, setModel] = useState(saved?.model ?? "");
  const preset = presets.find((one) => one.id === id);
  const filled = { ...(preset ? {} : { address }), ...(key ? { key } : {}) };
  const check = useMutation({ mutationFn: () => api.aiModels(id, filled) });
  const save = useSave(id, onDone);
  const again = () => {
    check.reset();
    save.reset();
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (check.isPending || save.isPending) return;
    if (check.isSuccess) save.mutate({ ...filled, model });
    else check.mutate();
  };
  return (
    <form className="space-y-3" onSubmit={submit} autoComplete="off">
      {!saved && (
        <label className="block text-sm">
          {t.ais.which}
          <select
            className={FIELD}
            value={id}
            onChange={(event) => {
              setId(event.target.value);
              setKey("");
              setModel("");
              again();
            }}
          >
            {presets.map((one) => (
              <option key={one.id} value={one.id}>
                {one.name}
              </option>
            ))}
            {other && <option value="other">{t.ais.other}</option>}
          </select>
        </label>
      )}
      {preset ? (
        <p className="text-sm text-muted">{preset.note}</p>
      ) : (
        <label className="block text-sm">
          {t.ais.address}
          <input
            className={FIELD}
            value={address}
            placeholder="https://api.example.com/v1"
            onChange={(event) => {
              setAddress(event.target.value);
              again();
            }}
          />
        </label>
      )}
      <label className="block text-sm">
        {preset ? t.ais.key : t.ais.keyIfNeeded}
        <input
          type="password"
          autoComplete="off"
          spellCheck={false}
          aria-describedby={keyHelp}
          className={FIELD}
          value={key}
          placeholder={saved ? t.ais.keepKey : undefined}
          onChange={(event) => {
            setKey(event.target.value);
            again();
          }}
        />
      </label>
      <div id={keyHelp} className="space-y-2 text-sm text-muted">
        <p>{t.ais.keyMeans}</p>
        <p>{t.ais.keyKept}</p>
        {preset && (
          <p>
            {t.ais.getKey} <Address url={preset.key_page} />
          </p>
        )}
      </div>
      {check.isSuccess && (
        <>
          <p role="status" className="flex items-center gap-2 text-sm">
            <Check className="size-4 text-teal-strong" aria-hidden="true" />
            {t.ais.works}
          </p>
          <PickModel models={check.data} model={model} onPick={setModel} />
        </>
      )}
      <Problem error={check.error ?? save.error} />
      {check.isSuccess ? (
        <BusyButton type="submit" busy={save.isPending} disabled={!model.trim()}>
          {t.ais.save}
        </BusyButton>
      ) : (
        <BusyButton type="submit" busy={check.isPending}>
          {t.ais.check}
        </BusyButton>
      )}
    </form>
  );
}
