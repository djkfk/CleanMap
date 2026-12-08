import { describe, expect, it } from "vitest";
import { IPC_COMMANDS, IPC_EVENTS } from "./tauri";

describe("IPC contract", () => {
  it("test_ipc_command_names_match_spec", () => {
    expect(Object.values(IPC_COMMANDS).sort()).toEqual(
      [
        "cancel_scan",
        "execute_recycle_cleanup",
        "get_all_green_candidates",
        "get_app_context",
        "get_cleanup_history",
        "get_node_detail",
        "get_treemap_viewport",
        "open_in_explorer",
        "open_system_tool",
        "precheck_cleanup",
        "recycle_single_yellow_node",
        "request_elevation_restart",
        "start_scan",
      ].sort()
    );
    expect(Object.values(IPC_EVENTS).sort()).toEqual(
      ["cleanup:progress", "l2:batch_updated", "scan:completed", "scan:progress"].sort()
    );
  });
});
