import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { isValidCrateCode, normalizeCrateCode } from "@/lib/crate";

export function JoinPage() {
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const navigate = useNavigate();

  function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const cleaned = normalizeCrateCode(code);
    if (!isValidCrateCode(cleaned)) {
      setError("Enter a valid 6-character Crockford base32 crate code.");
      return;
    }
    setError(null);
    void navigate(`/c/${cleaned}`);
  }

  return (
    <div className="mx-auto max-w-md space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          CROCKFORD BASE32 ENTRY
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Join crate by code
        </h1>
      </div>

      <form
        onSubmit={handleSubmit}
        className="space-y-4 rounded-lg border border-border bg-surface p-4"
        noValidate
      >
        <div className="space-y-1.5">
          <label
            htmlFor="crate-code"
            className="block font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
          >
            6-character crate code
          </label>
          <input
            id="crate-code"
            name="code"
            type="text"
            inputMode="text"
            autoComplete="off"
            maxLength={6}
            value={code}
            onChange={(e) => {
              setCode(normalizeCrateCode(e.target.value));
              setError(null);
            }}
            placeholder="7K4M9P"
            aria-invalid={Boolean(error)}
            className="w-full rounded-md border border-border-strong bg-sunken px-3 py-2 font-mono-tabular text-base tracking-widest text-ink placeholder:text-ink-subtle"
          />
          {error && <p className="text-xs text-status-danger">{error}</p>}
        </div>
        <Button type="submit" className="w-full" disabled={code.trim().length === 0}>
          Preview crate
        </Button>
      </form>
    </div>
  );
}
