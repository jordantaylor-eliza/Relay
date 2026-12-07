import {
  GetObjectCommand,
  HeadObjectCommand,
  paginateListObjectsV2,
  PutObjectCommand,
  S3ServiceException,
  type S3Client,
} from "@aws-sdk/client-s3";
import { PreconditionError, type ObjectHead, type PutCondition, type Storage } from "./types";

function isMissingObject(error: unknown) {
  return error instanceof S3ServiceException
    && error.$metadata.httpStatusCode === 404
    && error.name !== "NoSuchBucket";
}

function requireEtag(etag: string | undefined, key: string): ObjectHead {
  if (!etag) throw new Error(`Missing S3 etag for ${key}`);
  return { etag };
}

export class S3Storage implements Storage {
  constructor(private readonly client: S3Client, private readonly bucket: string) {}

  async get(key: string) {
    try {
      const { Body, ETag } = await this.client.send(new GetObjectCommand({ Bucket: this.bucket, Key: key }));
      if (!Body) throw new Error(`Missing S3 body for ${key}`);
      const body = await Body.transformToString();
      return { ...requireEtag(ETag, key), body };
    } catch (error) {
      if (isMissingObject(error)) return null;
      throw error;
    }
  }

  async head(key: string) {
    try {
      const { ETag } = await this.client.send(new HeadObjectCommand({ Bucket: this.bucket, Key: key }));
      return requireEtag(ETag, key);
    } catch (error) {
      if (isMissingObject(error)) return null;
      throw error;
    }
  }

  async put(key: string, body: string, condition: PutCondition) {
    const headers = condition.ifNoneMatch === "*" ? { IfNoneMatch: "*" } : { IfMatch: condition.ifMatch };
    try {
      const { ETag } = await this.client.send(new PutObjectCommand({
        Bucket: this.bucket,
        Key: key,
        Body: body,
        ContentLength: Buffer.byteLength(body, "utf8"),
        ...headers,
      }));
      return requireEtag(ETag, key);
    } catch (error) {
      if (
        (error instanceof S3ServiceException && error.$metadata.httpStatusCode === 412)
        || (condition.ifMatch !== undefined && isMissingObject(error))
      ) {
        throw new PreconditionError(key);
      }
      throw error;
    }
  }

  async list(prefix: string) {
    const keys: string[] = [];
    const pages = paginateListObjectsV2({ client: this.client }, {
      Bucket: this.bucket,
      Prefix: prefix,
      EncodingType: "url",
    });

    for await (const page of pages) {
      for (const object of page.Contents ?? []) {
        if (object.Key === undefined) throw new Error("S3 list entry is missing its key");
        keys.push(decodeURIComponent(object.Key));
      }
    }
    return keys;
  }
}
