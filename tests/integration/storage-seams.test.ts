import { describe, expect, test } from "bun:test";
import { readThread, sendMessage } from "../../core/src";
import { backends } from "./fixture";

for (const { name, open } of backends) {
  describe(name, () => {
    test("legacy backends store and read messages without pod capabilities", async () => {
      const fixture = await open();
      try {
        const message = { thread: "work", id: "job", from: "lead", to: "builder", body: "Build it" };

        expect(fixture.storage.capabilities).toBeUndefined();
        expect(await sendMessage(fixture.storage, message)).toEqual({ ...message, seq: 1 });
        expect(await readThread(fixture.peer, { thread: message.thread })).toEqual([{ ...message, seq: 1 }]);
      } finally {
        await fixture.close();
      }
    });
  });
}
