// URL deep-linking (?example=<id>) and unsaved-work recovery for the Web Editor.
// Kept DOM-free so every branch can be unit-tested directly under Node.

export interface DeepLinkExampleRef {
  readonly id: string;
  readonly filename: string;
  readonly source: string;
}

export interface DeepLinkUserSketchRef {
  readonly id: string;
  readonly filename: string;
  readonly source: string;
}

export interface InitialDocumentInput {
  search: string;
  isReload: boolean;
  examples: ReadonlyArray<DeepLinkExampleRef>;
  userSketches: ReadonlyArray<DeepLinkUserSketchRef>;
  savedActiveDoc: string | null;
  savedActiveExample: string | null;
  getSavedExampleCode: (id: string) => string | null;
  allocateFilename: (baseStem: string, takenLower: ReadonlySet<string>) => string;
}

export interface InitialDocumentResolution {
  target:
    | { kind: "example"; exampleId: string; source: string }
    | { kind: "user"; sketchId: string; source: string }
    | null;
  clearExampleCodeIds: string[];
  sketchesToSave: Array<{ filename: string; source: string }>;
  recoverableSketch: {
    existingUserSketchId: string | null;
    filename: string;
  } | null;
  notice: string | null;
  /**
   * Desired `example` query parameter after load:
   * - `undefined`: leave URL unchanged
   * - `string`: set `?example=<id>`
   * - `null`: remove `example` parameter
   */
  urlExampleId: string | null | undefined;
}

export function parseExampleParam(search: string): string | null {
  const params = new URLSearchParams(search);
  const raw = params.get("example");
  if (raw === null) return null;
  const trimmed = raw.trim();
  return trimmed.length > 0 ? trimmed : null;
}

export function findExampleByQuery<T extends DeepLinkExampleRef>(
  examples: ReadonlyArray<T>,
  rawQuery: string,
): T | null {
  const normalized = rawQuery.trim().replace(/\.rs$/i, "");
  if (!normalized) return null;
  const exact = examples.find((e) => e.id === normalized);
  if (exact) return exact;
  const lower = normalized.toLowerCase();
  return examples.find((e) => e.id.toLowerCase() === lower) ?? null;
}

export function buildExampleUrl(currentHref: string, exampleId: string | null): string {
  const url = new URL(currentHref);
  if (exampleId && exampleId.trim().length > 0) {
    url.searchParams.set("example", exampleId.trim());
  } else {
    url.searchParams.delete("example");
  }
  return url.toString();
}

export function resolveInitialDocument(
  input: InitialDocumentInput,
): InitialDocumentResolution {
  const {
    search,
    isReload,
    examples,
    userSketches,
    savedActiveDoc,
    savedActiveExample,
    getSavedExampleCode,
    allocateFilename,
  } = input;

  const defaultEx = examples.find((e) => e.id === "rectangle") ?? examples[0] ?? null;
  const requestedRaw = parseExampleParam(search);

  // Normal boot (no ?example parameter): restore last saved document or default example.
  if (requestedRaw === null) {
    if (savedActiveDoc?.startsWith("user:")) {
      const id = savedActiveDoc.slice(5);
      const sk = userSketches.find((s) => s.id === id);
      if (sk) {
        return {
          target: { kind: "user", sketchId: sk.id, source: sk.source },
          clearExampleCodeIds: [],
          sketchesToSave: [],
          recoverableSketch: null,
          notice: null,
          urlExampleId: undefined,
        };
      }
    } else if (savedActiveDoc?.startsWith("example:")) {
      const id = savedActiveDoc.slice(8);
      const ex = examples.find((e) => e.id === id);
      if (ex) {
        return {
          target: {
            kind: "example",
            exampleId: ex.id,
            source: getSavedExampleCode(ex.id) ?? ex.source,
          },
          clearExampleCodeIds: [],
          sketchesToSave: [],
          recoverableSketch: null,
          notice: null,
          urlExampleId: undefined,
        };
      }
    }

    const fallbackEx =
      (savedActiveExample
        ? examples.find((e) => e.id === savedActiveExample)
        : undefined) ?? defaultEx;

    if (!fallbackEx) {
      return {
        target: null,
        clearExampleCodeIds: [],
        sketchesToSave: [],
        recoverableSketch: null,
        notice: null,
        urlExampleId: undefined,
      };
    }

    return {
      target: {
        kind: "example",
        exampleId: fallbackEx.id,
        source: getSavedExampleCode(fallbackEx.id) ?? fallbackEx.source,
      },
      clearExampleCodeIds: [],
      sketchesToSave: [],
      recoverableSketch: null,
      notice: null,
      urlExampleId: undefined,
    };
  }

  // Deep-linked boot (?example=<name>).
  const matched = findExampleByQuery(examples, requestedRaw);
  const isUnknown = matched === null;
  const targetEx = matched ?? defaultEx;

  if (!targetEx) {
    return {
      target: null,
      clearExampleCodeIds: [],
      sketchesToSave: [],
      recoverableSketch: null,
      notice: `UNKNOWN EXAMPLE "${requestedRaw}" -- NO EXAMPLES AVAILABLE`,
      urlExampleId: null,
    };
  }

  // Reloading the page while already editing the same deep-linked example keeps in-progress edits.
  if (!isUnknown && isReload && savedActiveDoc === `example:${targetEx.id}`) {
    return {
      target: {
        kind: "example",
        exampleId: targetEx.id,
        source: getSavedExampleCode(targetEx.id) ?? targetEx.source,
      },
      clearExampleCodeIds: [],
      sketchesToSave: [],
      recoverableSketch: null,
      notice: null,
      urlExampleId: targetEx.id,
    };
  }

  const takenLower = new Set(userSketches.map((s) => s.filename.toLowerCase()));
  const sketchesToSave: Array<{ filename: string; source: string }> = [];
  const clearExampleCodeIds: string[] = [];
  let recoverableSketch: { existingUserSketchId: string | null; filename: string } | null = null;

  const preserveModifiedExample = (
    ex: DeepLinkExampleRef,
    modifiedSource: string,
  ): { existingUserSketchId: string | null; filename: string } => {
    const existingUser = userSketches.find((s) => s.source === modifiedSource);
    if (existingUser) {
      return { existingUserSketchId: existingUser.id, filename: existingUser.filename };
    }
    const existingPending = sketchesToSave.find((s) => s.source === modifiedSource);
    if (existingPending) {
      return { existingUserSketchId: null, filename: existingPending.filename };
    }
    const filename = allocateFilename(ex.id, takenLower);
    takenLower.add(filename.toLowerCase());
    sketchesToSave.push({ filename, source: modifiedSource });
    return { existingUserSketchId: null, filename };
  };

  // 1. Preserve previously active work (either a MY SKETCHES doc or modified example buffer).
  if (savedActiveDoc?.startsWith("user:")) {
    const prevUserId = savedActiveDoc.slice(5);
    const prevUser = userSketches.find((s) => s.id === prevUserId);
    if (prevUser) {
      recoverableSketch = {
        existingUserSketchId: prevUser.id,
        filename: prevUser.filename,
      };
    }
  } else {
    const prevExampleId = savedActiveDoc?.startsWith("example:")
      ? savedActiveDoc.slice(8)
      : savedActiveExample;
    if (prevExampleId) {
      const prevEx = examples.find((e) => e.id === prevExampleId);
      if (prevEx) {
        const prevSavedCode = getSavedExampleCode(prevEx.id);
        if (prevSavedCode !== null && prevSavedCode !== prevEx.source) {
          recoverableSketch = preserveModifiedExample(prevEx, prevSavedCode);
          clearExampleCodeIds.push(prevEx.id);
        }
      }
    }
  }

  // 2. Also preserve any unsaved edits stored on the target example itself so opening
  //    the deep link shows the clean example without losing prior edits.
  if (!clearExampleCodeIds.includes(targetEx.id)) {
    const targetSavedCode = getSavedExampleCode(targetEx.id);
    if (targetSavedCode !== null && targetSavedCode !== targetEx.source) {
      const preservedTarget = preserveModifiedExample(targetEx, targetSavedCode);
      if (!recoverableSketch) {
        recoverableSketch = preservedTarget;
      }
      clearExampleCodeIds.push(targetEx.id);
    }
  }

  let notice: string | null = null;
  if (isUnknown) {
    if (recoverableSketch) {
      notice =
        sketchesToSave.length > 0
          ? `UNKNOWN EXAMPLE "${requestedRaw}" -- OPENED ${targetEx.filename} (PREVIOUS EDITS SAVED IN MY SKETCHES AS ${recoverableSketch.filename})`
          : `UNKNOWN EXAMPLE "${requestedRaw}" -- OPENED ${targetEx.filename} (YOUR SKETCH ${recoverableSketch.filename} IS IN MY SKETCHES)`;
    } else {
      notice = `UNKNOWN EXAMPLE "${requestedRaw}" -- OPENED DEFAULT (${targetEx.filename})`;
    }
  } else if (recoverableSketch) {
    notice =
      sketchesToSave.length > 0
        ? `OPENED ${targetEx.filename} -- PREVIOUS EDITS SAVED IN MY SKETCHES AS ${recoverableSketch.filename}`
        : `OPENED ${targetEx.filename} -- YOUR SKETCH ${recoverableSketch.filename} IS STILL IN MY SKETCHES`;
  }

  return {
    target: {
      kind: "example",
      exampleId: targetEx.id,
      source: targetEx.source,
    },
    clearExampleCodeIds,
    sketchesToSave,
    recoverableSketch,
    notice,
    urlExampleId: targetEx.id,
  };
}
