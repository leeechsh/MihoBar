// A profile with a broken override.yaml (scripts/test.sh gives this file
// a home of its own): the core does not start, and the alert offers the
// override's page.
import { expect, open, test } from "nsh/test";

test("a broken override stops the start and leads to its page", async () => {
  const app = await open(".", { platform: "macos", locale: "zh-Hans-CN", network: "live" });
  app.onDialog((d) => (d.buttons.includes("编辑覆写…") ? "编辑覆写…" : null));
  await app.press("启动内核 >> nth=1");
  await app.waitUntil(() => app.dialogs().length > 0, { timeout: 20000 });
  const alert = app.dialogs()[0];
  expect(alert.title).toBe("配置校验失败");
  expect(alert.buttons).toContain("编辑覆写…");
  // The runner answers a dialog (onDialog) as an action step ends.
  await app.press("节点");
  await app.waitFor("启用覆写", { timeout: 5000 });
}, 60000);
