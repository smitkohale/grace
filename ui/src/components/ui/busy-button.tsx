import { LoaderCircle, type LucideIcon } from "lucide-react";
import { Button, type ButtonProps } from "./button";

/**
 * A button that shows it's working. It isn't disabled meanwhile, which would
 * drop the keyboard's focus, so what it does has to ignore a second press.
 */
export function BusyButton({
  busy,
  icon: Icon,
  children,
  ...props
}: Omit<ButtonProps, "asChild"> & { busy: boolean; icon?: LucideIcon }) {
  return (
    <Button aria-busy={busy} {...props}>
      {busy ? (
        <LoaderCircle className="animate-spin" aria-hidden="true" />
      ) : (
        Icon && <Icon aria-hidden="true" />
      )}
      {children}
    </Button>
  );
}
