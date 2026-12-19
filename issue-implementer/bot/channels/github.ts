import { defaultGitHubAuth, githubChannel } from "@grok/agent-sdk/channels/github";
import {
  ISSUE_REPO,
  implementationCloud,
  implementationKey,
  implementationMessage,
} from "../lib/repo.js";

export default githubChannel({
  botName: "issue-implementer",
  cursorAccount: {
    repos: [ISSUE_REPO.fullName],
    permissions: "contents-write",
  },
  continuation: "github.issue/v2",
  webhookEvents: ["issues"],
  onPullRequest: () => null,
  onComment: () => null,
  onIssue: async (ctx, issue) => {
    if (issue.action !== "opened" && issue.action !== "reopened") {
      return null;
    }
    if (ctx.repository.fullName !== ISSUE_REPO.fullName) {
      return null;
    }

    const key = implementationKey(issue.number);
    const previous = await ctx.host.kv.get(key);
    if (issue.action === "opened" && previous !== undefined) {
      return null;
    }

    await ctx.host.kv.put(key, {
      status: "started",
      issue: issue.number,
      action: issue.action,
    });

    return {
      auth: defaultGitHubAuth(ctx),
      title: `Issue #${issue.number}`,
      message: implementationMessage(issue.number, issue.title),
      cloud: implementationCloud(),
      admission: "coalesce",
    };
  },
});
