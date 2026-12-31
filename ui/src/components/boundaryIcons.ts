import {
  FilePenLine,
  Flag,
  Forward,
  Layers,
  type LucideIcon,
  RotateCcw,
  Shuffle,
} from "lucide-react";
import type { BoundaryKind } from "../lib/api";

/** One icon per kind of context change, wherever they're listed. */
export const BOUNDARY_ICON: Record<BoundaryKind, LucideIcon> = {
  session_start: Flag,
  compaction: Layers,
  resume: RotateCcw,
  model_switch: Shuffle,
  instructions_changed: FilePenLine,
  handoff: Forward,
};
