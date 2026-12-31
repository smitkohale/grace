import type { Arrival, Carried, HandoffPlan } from "./api";

/** The rules and decisions that the other AI wouldn't get as things are. */
export function wouldMiss(plan: HandoffPlan): Carried[] {
  return [...plan.rules, ...plan.decisions].filter((one) => !one.loads);
}

/**
 * The chat that counts: the last one with an answer, because a note can be
 * sent again, with the rules this time. Before any answer, the last one.
 */
export function leading(arrivals: Arrival[]): Arrival | undefined {
  const lastFirst = [...arrivals].reverse();
  return lastFirst.find((arrival) => arrival.got) ?? lastFirst[0];
}
