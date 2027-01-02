import { describe, expect, it } from "vitest";
import { amount, dollars, size } from "./moment";

describe("money", () => {
  it("rounds up, so it's never less than it is", () => {
    expect(dollars(0)).toBe("$0.00");
    expect(dollars(1)).toBe("$0.01");
    expect(dollars(1_200_000)).toBe("$1.20");
    expect(dollars(1_200_001)).toBe("$1.21");
  });

  it("takes an amount the way people write it", () => {
    expect(amount("2.90")).toBe(2_900_000);
    expect(amount(" $3 ")).toBe(3_000_000);
    expect(amount("2,5")).toBe(2_500_000);
    for (const bad of ["", "0", "-1", "1,000.50", "a lot", ".", "1e9", "NaN"]) {
      expect(amount(bad), bad).toBeNull();
    }
  });

  it("says sizes in words", () => {
    expect([size(1), size(2_100), size(1_250_000)]).toEqual(["1 KB", "3 KB", "1.3 MB"]);
  });
});
