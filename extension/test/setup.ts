import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

// The first query for a role in a file takes about half a second, and more on
// a busy computer. With the usual limit of one second, a test could give up
// before it looked at the page a second time.
configure({ asyncUtilTimeout: 4000 });

afterEach(() => cleanup());
