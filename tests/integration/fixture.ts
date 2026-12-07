import { S3Client } from "@aws-sdk/client-s3";
import type { Storage } from "../../core/src";
import { LocalDirStorage } from "../../core/src/storage/local";
import { S3Storage } from "../../core/src/storage/s3";
import { openLocalEnvironment, openMockS3Environment } from "../fixtures";

export interface Fixture {
  storage: Storage;
  peer: Storage;
  close(): Promise<void>;
}

async function openLocalStorage(): Promise<Fixture> {
  const { env, close } = await openLocalEnvironment();
  const storage = new LocalDirStorage(env.RELAY_DIR);
  const peer = new LocalDirStorage(env.RELAY_DIR);
  return {
    storage,
    peer,
    async close() {
      storage.close();
      peer.close();
      await close();
    },
  };
}

async function openMockS3Storage(): Promise<Fixture> {
  const { env, close } = openMockS3Environment();
  const connect = () => new S3Client({
    endpoint: env.AWS_ENDPOINT_URL_S3,
    region: env.AWS_REGION,
    forcePathStyle: true,
    credentials: { accessKeyId: env.AWS_ACCESS_KEY_ID, secretAccessKey: env.AWS_SECRET_ACCESS_KEY },
  });
  const client = connect();
  const peer = connect();
  return {
    storage: new S3Storage(client, env.RELAY_S3_BUCKET),
    peer: new S3Storage(peer, env.RELAY_S3_BUCKET),
    async close() {
      client.destroy();
      peer.destroy();
      await close();
    },
  };
}

export const backends = [
  { name: "local", open: openLocalStorage },
  { name: "s3", open: openMockS3Storage },
];
