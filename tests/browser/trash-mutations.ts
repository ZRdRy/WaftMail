type Mutation = { threadIds: string[]; action: string };

/** Keep explicit restores separate from undoing a move with its original token. */
export function trashMutations(apply: (change: Mutation) => void) {
  const mutations: Mutation[] = [];
  const pending = new Map<string, string[]>();

  function mutate({ threadIds, action }: Mutation) {
    mutations.push({ threadIds, action });
    apply({ threadIds, action });
    return null;
  }

  function moveWithUndo(request: Mutation) {
    if (request.action !== "trash") throw new Error("Unexpected move: " + request.action);
    mutate(request);
    const token = "trash-" + mutations.length;
    pending.set(token, request.threadIds);
    return token;
  }

  function undoMoves(tokens: string[]) {
    if (!tokens.length || tokens.some((token) => !pending.has(token))) return false;
    const threadIds = tokens.flatMap((token) => pending.get(token)!);
    for (const token of tokens) pending.delete(token);
    mutations.push({ threadIds, action: "undo" });
    apply({ threadIds, action: "restore" });
    return true;
  }

  return { mutations, mutate, moveWithUndo, undoMoves };
}
