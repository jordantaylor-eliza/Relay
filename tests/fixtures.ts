import { createHash } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { StoredObject } from "../core/src";

export interface BackendEnvironment {
  env: Record<string, string>;
  close(): void | Promise<void>;
}

export async function openLocalEnvironment() {
  const directory = await mkdtemp(join(tmpdir(), "relay-local-"));
  return {
    env: { RELAY_BACKEND: "local", RELAY_DIR: directory },
    close: () => rm(directory, { recursive: true, force: true }),
  } satisfies BackendEnvironment;
}

function xml(content: string, status = 200) {
  return new Response(content, { status, headers: { "content-type": "application/xml" } });
}

export function openMockS3Environment() {
  const bucket = "relay-test";
  const objects = new Map<string, StoredObject>();
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request) {
      const { pathname, searchParams } = new URL(request.url);
      if (pathname === `/${bucket}/` && searchParams.get("list-type") === "2") {
        const offset = Number(searchParams.get("continuation-token") ?? 0);
        const prefix = searchParams.get("prefix") ?? "";
        const keys = [...objects.keys()].filter(key => key.startsWith(prefix)).sort();
        const page = keys.slice(offset, offset + 2);
        const truncated = offset + page.length < keys.length;
        const token = truncated ? `<NextContinuationToken>${offset + page.length}</NextContinuationToken>` : "";
        return xml(`<ListBucketResult><EncodingType>url</EncodingType><IsTruncated>${truncated}</IsTruncated>${token}`
          + page.map(key => `<Contents><Key>${encodeURIComponent(key)}</Key></Contents>`).join("")
          + "</ListBucketResult>");
      }

      const root = `/${bucket}/`;
      if (!pathname.startsWith(root)) return xml("<Error><Code>NoSuchBucket</Code></Error>", 404);
      const key = decodeURIComponent(pathname.slice(root.length));
      if (request.method === "PUT") {
        const body = await request.text();
        const current = objects.get(key);
        const ifMatch = request.headers.get("if-match");
        const ifNoneMatch = request.headers.get("if-none-match");

        if (ifMatch && !current) return xml("<Error><Code>NoSuchKey</Code></Error>", 404);
        if ((ifNoneMatch === "*" && current) || (ifMatch && current?.etag !== ifMatch)) {
          return xml("<Error><Code>PreconditionFailed</Code></Error>", 412);
        }

        const etag = `"${createHash("md5").update(body).digest("hex")}"`;
        objects.set(key, { body, etag });
        return new Response(null, { headers: { etag } });
      }

      const current = objects.get(key);
      if (request.method === "HEAD") {
        return current ? new Response(null, { headers: { etag: current.etag } }) : new Response(null, { status: 404 });
      }
      if (request.method === "GET") {
        return current
          ? new Response(current.body, { headers: { etag: current.etag } })
          : xml("<Error><Code>NoSuchKey</Code></Error>", 404);
      }
      return new Response(null, { status: 405 });
    },
  });

  return {
    env: {
      RELAY_BACKEND: "s3",
      RELAY_S3_BUCKET: bucket,
      AWS_ENDPOINT_URL_S3: server.url.href,
      AWS_REGION: "us-east-1",
      AWS_ACCESS_KEY_ID: "test",
      AWS_SECRET_ACCESS_KEY: "test",
    },
    close: () => server.stop(true),
  } satisfies BackendEnvironment;
}
