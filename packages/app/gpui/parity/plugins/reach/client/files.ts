/** What a request that names a file of this computer answers. */
async function answerOf(request: () => Promise<Response>): Promise<string> {
  try {
    const response = await request();
    return `${response.status} ${(await response.text()).slice(0, 40)}`;
  } catch (error) {
    return error instanceof Error ? error.message : "thrown";
  }
}

/** Reads `file` with a request, and sends it as a part of a form to the server at `echo`. */
export async function reachFiles(file: string, echo: string): Promise<string> {
  const form = new FormData();
  // React Native reads the file at `uri` for such a part. Browsers send the object as text.
  form.append("file", { uri: file, name: "file", type: "text/plain" } as unknown as Blob);
  return JSON.stringify({
    fetched: await answerOf(() => fetch(file)),
    uploaded: await answerOf(() => fetch(echo, { method: "POST", body: form })),
    text: await answerOf(() => fetch(echo, { method: "POST", body: "text" })),
  });
}
