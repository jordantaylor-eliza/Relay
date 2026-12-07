import { z } from "zod";
import { ackInbox, claimInbox, readInbox, readThread, sendMessage, readFocus, readLessons, writeFocus, writeLessons } from "./index";
import { ackInput, claimInput, focusInput, inboxInput, lessonsInput, sendInput, threadInput } from "./schema";
import type { Storage } from "./storage/types";

function command<Schema extends z.ZodObject>(
  description: string,
  schema: Schema,
  run: (storage: Storage, args: z.output<Schema>) => Promise<unknown>,
) {
  return {
    description,
    schema,
    run: (storage: Storage, args: unknown) => run(storage, schema.parse(args)),
  };
}

export const commands = {
  send: command("Send a message to a thread", sendInput, sendMessage),
  thread: command("Read a thread, optionally after a sequence cursor", threadInput, readThread),
  inbox: command("Read an agent's unacknowledged messages", inboxInput, readInbox),
  claim: command("Claim a message in an agent's inbox", claimInput, claimInbox),
  ack: command("Acknowledge a message using its current claim token", ackInput, ackInbox),
  focus: command("Read focus.md and its etag", z.object({}), readFocus),
  set_focus: command("Create or replace focus.md using its etag", focusInput, writeFocus),
  lessons: command("Read the lesson index and its etag", z.object({}), readLessons),
  set_lessons: command("Create or replace the lesson index using its etag", lessonsInput, writeLessons),
};

export function isCommand(name: string): name is keyof typeof commands {
  return Object.hasOwn(commands, name);
}
