import { S3Client } from "@aws-sdk/client-s3";
import { z } from "zod";
import { LocalDirStorage } from "./local";
import { S3Storage } from "./s3";
import type { Storage } from "./types";

const backend = z.enum(["local", "s3"]).default("local");

export function openStorage(env: NodeJS.ProcessEnv = process.env): Storage {
  if (backend.parse(env.RELAY_BACKEND) === "local") {
    return new LocalDirStorage(env.RELAY_DIR || ".relay");
  }

  const bucket = z.string().min(1, "RELAY_S3_BUCKET is required").parse(env.RELAY_S3_BUCKET ?? "");
  return new S3Storage(new S3Client({}), bucket);
}
