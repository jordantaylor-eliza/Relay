import { lessonsSchema, type focusInput, type lessonsInput } from "./schema";
import type { PutCondition, Storage } from "./storage/types";
import type { z } from "zod";

function condition(etag: string | null): PutCondition {
  return etag === null ? { ifNoneMatch: "*" } : { ifMatch: etag };
}

export function readFocus(storage: Storage) {
  return storage.get("focus.md");
}

export function writeFocus(storage: Storage, { body, etag }: z.infer<typeof focusInput>) {
  return storage.put("focus.md", body, condition(etag));
}

export async function readLessons(storage: Storage) {
  const index = await storage.get("lessons/index.json");
  return index ? { etag: index.etag, lessons: lessonsSchema.parse(JSON.parse(index.body)) } : null;
}

export function writeLessons(storage: Storage, { lessons, etag }: z.infer<typeof lessonsInput>) {
  return storage.put("lessons/index.json", JSON.stringify(lessons), condition(etag));
}
