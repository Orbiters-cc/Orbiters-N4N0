#!/usr/bin/env python3
"""
Extract factual locomotion controller logic, expression parameters, and menu
controls from VRChat locomotion `.unitypackage` archives.

Outputs ONLY structural state-machine logic (parameter definitions, menu
control types, states, transitions, conditions, exit times, and VRC Avatar
Parameter Drivers) — never animation clip curves, meshes, textures, or prefab
assets — respecting every prefab's licence.

Usage:
    python tools/locomotion-extract/extract.py \
        --prefabs-dir "H:\\metaverse\\ORBITERS\\locomotion prefabs" \
        --out-controllers crates/orbiters-n4n0-core/tests/fixtures/locomotion-controllers.json \
        --report
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import tarfile
from dataclasses import dataclass
from typing import Any

# Unity AnimatorConditionMode values
COND_MODES = {
    1: "if",
    2: "if_not",
    3: "greater",
    4: "less",
    6: "equals",
    7: "not_equal",
}

# Unity AnimatorControllerParameterType values
CTRL_PARAM_TYPES = {
    1: "float",
    3: "int",
    4: "bool",
    9: "trigger",
}

# VRCExpressionParameters.ValueType
EXPR_PARAM_TYPES = {
    0: "int",
    1: "float",
    2: "bool",
}

# VRCExpressionsMenu.Control.ControlType
MENU_CONTROL_TYPES = {
    101: "button",
    102: "toggle",
    103: "sub_menu",
    201: "two_axis_puppet",
    202: "four_axis_puppet",
    203: "radial_puppet",
}

# VRCAvatarParameterDriver.ChangeType
DRIVER_OPS = {
    0: "set",
    1: "add",
    2: "random",
    3: "copy",
}

# Known VRChat SDK3 MonoBehaviour script fileIDs (guid 67cc4cb7839cd3741b63733d5adf0442)
SCRIPT_PARAM_DRIVER = "-706344726"
SCRIPT_LOCO_CONTROL = "-453237297"
SCRIPT_EXPR_PARAMS = "-1506855854"
SCRIPT_EXPR_MENU = "-1432025686"


def load_unitypackage(pkg_path: str) -> tuple[dict[str, str], dict[str, bytes]]:
    """Single-pass streaming read of a .unitypackage (.tar.gz) archive."""
    paths: dict[str, str] = {}
    blobs: dict[str, bytes] = {}
    with tarfile.open(pkg_path, "r:gz") as tf:
        for member in tf:
            if not member.isfile():
                continue
            parts = member.name.replace("\\", "/").split("/")
            if len(parts) < 2:
                continue
            guid, leaf = parts[0], parts[1]
            if leaf == "pathname":
                raw = tf.extractfile(member)
                if raw is not None:
                    first = raw.read().decode("utf-8", "replace").replace("\r\n", "\n").strip().splitlines()
                    if first:
                        paths[guid] = first[0]
            elif leaf == "asset":
                # Keep YAML assets (controllers, menus, params, clips); skip large binary assets
                if member.size <= 6_000_000:
                    raw = tf.extractfile(member)
                    if raw is not None:
                        blobs[guid] = raw.read()
    return paths, blobs


def parse_unity_docs(text: str) -> dict[str, tuple[int, str]]:
    text = text.replace("\r\n", "\n")
    docs: dict[str, tuple[int, str]] = {}
    for part in re.split(r"(?=^--- !u!)", text, flags=re.M):
        hm = re.match(r"^--- !u!(\d+) &(-?\d+)", part)
        if hm:
            docs[hm.group(2)] = (int(hm.group(1)), part)
    return docs


def parse_clip_duration(data: bytes) -> float:
    text = data.decode("utf-8", "replace").replace("\r\n", "\n")
    m = re.search(r"m_StopTime:\s*([0-9.eE+-]+)", text)
    if m:
        return round(float(m.group(1)), 5)
    times = [float(x) for x in re.findall(r"\btime:\s*([0-9.eE+-]+)", text)]
    return round(max(times), 5) if times else 0.01667


def parse_expression_parameters(data: bytes) -> list[dict[str, Any]]:
    text = data.decode("utf-8", "replace").replace("\r\n", "\n")
    if "parameters:" not in text:
        return []
    out: list[dict[str, Any]] = []
    block = text.split("parameters:", 1)[1]
    for item in re.split(r"\n  - ", block):
        nm = re.search(r"name:\s*([^\n]*)", item)
        vt = re.search(r"valueType:\s*(\d+)", item)
        if not (nm and vt):
            continue
        name = nm.group(1).strip().strip("'\"")
        if not name or name.startswith(("This is an ", "Your avatar should ")):
            continue
        ptype = EXPR_PARAM_TYPES.get(int(vt.group(1)), "int")
        sv = re.search(r"saved:\s*(\d+)", item)
        dv = re.search(r"defaultValue:\s*([0-9.eE+-]+)", item)
        ns = re.search(r"networkSynced:\s*(\d+)", item)
        raw_def = float(dv.group(1)) if dv else 0.0
        default: Any = (
            bool(raw_def != 0.0)
            if ptype == "bool"
            else int(round(raw_def))
            if ptype == "int"
            else round(raw_def, 5)
        )
        out.append(
            {
                "name": name,
                "param_type": ptype,
                "default": default,
                "saved": bool(int(sv.group(1))) if sv else True,
                "synced": bool(int(ns.group(1))) if ns else True,
            }
        )
    return out


def parse_expressions_menu(
    guid: str,
    paths: dict[str, str],
    blobs: dict[str, bytes],
    visited: set[str] | None = None,
    prefix: str = "",
) -> list[dict[str, Any]]:
    if visited is None:
        visited = set()
    if guid in visited or guid not in blobs:
        return []
    visited.add(guid)
    text = blobs[guid].decode("utf-8", "replace").replace("\r\n", "\n")
    if "controls:" not in text:
        return []
    controls_block = text.split("controls:", 1)[1]
    results: list[dict[str, Any]] = []
    for item in re.split(r"(?:^|\n)  - ", controls_block):
        nm = re.search(r"^name:\s*([^\n]*)", item, flags=re.M)
        tp = re.search(r"^    type:\s*(\d+)", item, flags=re.M)
        if not (nm and tp):
            continue
        label = nm.group(1).strip().strip("'\"") or os.path.basename(paths.get(guid, "")).removesuffix(".asset")
        ctype = MENU_CONTROL_TYPES.get(int(tp.group(1)), f"type_{tp.group(1)}")
        pm = re.search(r"^    parameter:\s*\n\s+name:\s*([^\n]*)", item, flags=re.M)
        param = pm.group(1).strip().strip("'\"") if pm else ""
        vm = re.search(r"^    value:\s*([0-9.eE+-]+)", item, flags=re.M)
        val = float(vm.group(1)) if vm else 0.0
        sub_params = [
            s.strip().strip("'\"")
            for blk in re.findall(r"subParameters:\s*\n((?:\s+- name:[^\n]*\n?)+)", item)
            for s in re.findall(r"- name:\s*([^\n]*)", blk)
            if s.strip()
        ]
        full_label = f"{prefix}/{label}" if prefix else label
        if ctype == "sub_menu":
            sm = re.search(r"subMenu:\s*\{[^}]*guid:\s*([0-9a-f]{32})", item, flags=re.S)
            if sm:
                results.extend(parse_expressions_menu(sm.group(1), paths, blobs, visited, full_label))
        elif param or sub_params:
            entry: dict[str, Any] = {
                "path": full_label,
                "control_type": ctype,
            }
            if param:
                entry["param"] = param
                entry["value"] = int(round(val)) if abs(val - round(val)) < 1e-4 else round(val, 4)
            if sub_params:
                entry["sub_parameters"] = sub_params
            results.append(entry)
    return results


def parse_conditions(body: str) -> list[dict[str, Any]]:
    m = re.search(r"m_Conditions:\s*(.*?)(?=\n  m_)", body, flags=re.S)
    if not m or m.group(1).strip() == "[]":
        return []
    conds: list[dict[str, Any]] = []
    for blk in re.split(r"\n  - ", m.group(1)):
        cm = re.search(r"m_ConditionMode:\s*(\d+)", blk)
        ev = re.search(r"m_ConditionEvent:\s*([^\n]+)", blk)
        th = re.search(r"m_EventTreshold:\s*([0-9.eE+-]+)", blk)
        if cm and ev:
            conds.append(
                {
                    "mode": COND_MODES.get(int(cm.group(1)), "equals"),
                    "param": ev.group(1).strip().strip("'\""),
                    "threshold": float(th.group(1)) if th else 0.0,
                }
            )
    return conds


def parse_behaviour(body: str) -> dict[str, Any] | None:
    sm = re.search(r"m_Script:\s*\{fileID:\s*(-?\d+)", body)
    if not sm:
        return None
    script_id = sm.group(1)
    if script_id == SCRIPT_PARAM_DRIVER or ("parameters:" in body and "localOnly:" in body):
        local_only = bool(re.search(r"localOnly:\s*1\b", body))
        pblock = body.split("parameters:", 1)[1] if "parameters:" in body else ""
        ops: list[dict[str, Any]] = []
        for item in re.split(r"\n  - ", pblock):
            tm = re.search(r"type:\s*(\d+)", item)
            nm = re.search(r"name:\s*([^\n]+)", item)
            if not (tm and nm):
                continue
            op_name = DRIVER_OPS.get(int(tm.group(1)), "set")
            param = nm.group(1).strip().strip("'\"")
            if not param:
                continue
            val_m = re.search(r"\bvalue:\s*([0-9.eE+-]+)", item)
            src_m = re.search(r"\bsource:\s*([^\n]*)", item)
            vmin_m = re.search(r"\bvalueMin:\s*([0-9.eE+-]+)", item)
            vmax_m = re.search(r"\bvalueMax:\s*([0-9.eE+-]+)", item)
            chance_m = re.search(r"\bchance:\s*([0-9.eE+-]+)", item)
            op: dict[str, Any] = {"op": op_name, "param": param}
            if op_name in ("set", "add"):
                op["value"] = float(val_m.group(1)) if val_m else 0.0
            elif op_name == "copy":
                op["source"] = src_m.group(1).strip().strip("'\"") if src_m else ""
            elif op_name == "random":
                op["min"] = float(vmin_m.group(1)) if vmin_m else 0.0
                op["max"] = float(vmax_m.group(1)) if vmax_m else 1.0
                op["chance"] = float(chance_m.group(1)) if chance_m else 0.5
            ops.append(op)
        if ops:
            return {"kind": "driver", "local_only": local_only, "ops": ops}
    elif script_id == SCRIPT_LOCO_CONTROL or "disableLocomotion:" in body:
        dm = re.search(r"disableLocomotion:\s*(\d+)", body)
        if dm:
            return {"kind": "locomotion", "disable": bool(int(dm.group(1)))}
    return None


def parse_behaviours_list(body: str, docs: dict[str, tuple[int, str]]) -> tuple[list[dict[str, Any]], bool | None]:
    m = re.search(r"m_StateMachineBehaviours:\s*(.*?)(?=\n  m_|\Z)", body, flags=re.S)
    if not m or m.group(1).strip() == "[]":
        return [], None
    drivers: list[dict[str, Any]] = []
    disable_loco: bool | None = None
    for fid in re.findall(r"fileID:\s*(-?\d+)", m.group(1)):
        if fid not in docs:
            continue
        parsed = parse_behaviour(docs[fid][1])
        if parsed is None:
            continue
        if parsed["kind"] == "driver":
            drivers.extend(parsed["ops"])
        elif parsed["kind"] == "locomotion":
            disable_loco = parsed["disable"]
    return drivers, disable_loco


def parse_controller(
    ctrl_data: bytes,
    clip_durations: dict[str, float],
    layers_filter: set[str] | None = None,
) -> dict[str, Any]:
    text = ctrl_data.decode("utf-8", "replace").replace("\r\n", "\n")
    docs = parse_unity_docs(text)
    ctrl_doc = next((body for cls, body in docs.values() if cls == 91), None)
    if ctrl_doc is None:
        return {"parameters": [], "layers": []}

    # Controller parameters
    params: list[dict[str, Any]] = []
    pm = re.search(r"m_AnimatorParameters:\s*(.*?)(?=\n  m_AnimatorLayers:)", ctrl_doc, flags=re.S)
    if pm and pm.group(1).strip() != "[]":
        for item in re.split(r"\n  - ", pm.group(1)):
            nm = re.search(r"m_Name:\s*([^\n]+)", item)
            tp = re.search(r"m_Type:\s*(\d+)", item)
            if not (nm and tp):
                continue
            ptype = CTRL_PARAM_TYPES.get(int(tp.group(1)), "float")
            df = re.search(r"m_DefaultFloat:\s*([0-9.eE+-]+)", item)
            di = re.search(r"m_DefaultInt:\s*(-?\d+)", item)
            db = re.search(r"m_DefaultBool:\s*(\d+)", item)
            default: Any = (
                bool(int(db.group(1)))
                if ptype == "bool"
                else int(di.group(1))
                if ptype == "int"
                else float(df.group(1))
                if df
                else 0.0
            )
            params.append({"name": nm.group(1).strip().strip("'\""), "param_type": ptype, "default": default})

    # Layers
    layers_out: list[dict[str, Any]] = []
    lm = re.search(r"m_AnimatorLayers:\s*(.*)", ctrl_doc, flags=re.S)
    if not lm:
        return {"parameters": params, "layers": []}

    for lblk in re.split(r"\n  - serializedVersion:", lm.group(1)):
        nm = re.search(r"m_Name:\s*([^\n]+)", lblk)
        sm = re.search(r"m_StateMachine:\s*\{fileID:\s*(-?\d+)", lblk)
        if not (nm and sm):
            continue
        lname = nm.group(1).strip().strip("'\"")
        if layers_filter is not None and lname not in layers_filter:
            continue
        root_sm_id = sm.group(1)

        # Assign compact integer indices to all SMs and states reachable in this layer
        sm_ids: list[str] = []
        state_ids: list[str] = []
        sm_index: dict[str, int] = {}
        state_index: dict[str, int] = {}

        def collect_sm(fid: str) -> None:
            if fid in sm_index or fid not in docs:
                return
            sm_index[fid] = len(sm_ids)
            sm_ids.append(fid)
            body = docs[fid][1]
            cs = re.search(r"m_ChildStates:\s*(.*?)(?=\n  m_ChildStateMachines:)", body, flags=re.S)
            if cs:
                for sid in re.findall(r"m_State:\s*\{fileID:\s*(-?\d+)", cs.group(1)):
                    if sid not in state_index and sid in docs:
                        state_index[sid] = len(state_ids)
                        state_ids.append(sid)
            csm = re.search(r"m_ChildStateMachines:\s*(.*?)(?=\n  m_AnyStateTransitions:)", body, flags=re.S)
            if csm:
                for sub_id in re.findall(r"m_StateMachine:\s*\{fileID:\s*(-?\d+)", csm.group(1)):
                    collect_sm(sub_id)

        collect_sm(root_sm_id)

        def parse_transition(tid: str, is_entry_or_sm: bool) -> dict[str, Any] | None:
            if tid not in docs:
                return None
            tbody = docs[tid][1]
            if re.search(r"m_Mute:\s*1\b", tbody):
                return None
            ds = re.search(r"m_DstState:\s*\{fileID:\s*(-?\d+)", tbody)
            dsm = re.search(r"m_DstStateMachine:\s*\{fileID:\s*(-?\d+)", tbody)
            isex = re.search(r"m_IsExit:\s*(\d+)", tbody)
            dst_state = state_index.get(ds.group(1)) if ds and ds.group(1) != "0" else None
            dst_sm = sm_index.get(dsm.group(1)) if dsm and dsm.group(1) != "0" else None
            is_exit = bool(int(isex.group(1))) if isex else False
            if dst_state is None and dst_sm is None and not is_exit:
                return None
            tr: dict[str, Any] = {"conds": parse_conditions(tbody)}
            if dst_state is not None:
                tr["dst_state"] = dst_state
            elif dst_sm is not None:
                tr["dst_sm"] = dst_sm
            else:
                tr["is_exit"] = True
            if not is_entry_or_sm:
                het = bool(re.search(r"m_HasExitTime:\s*1\b", tbody))
                if het:
                    et = re.search(r"m_ExitTime:\s*([0-9.eE+-]+)", tbody)
                    tr["has_exit_time"] = True
                    tr["exit_time"] = round(float(et.group(1)), 5) if et else 1.0
                cts = re.search(r"m_CanTransitionToSelf:\s*(\d+)", tbody)
                if cts and int(cts.group(1)) == 0:
                    tr["can_self"] = False
            return tr

        # Build SM records with parent pointers
        parent_sm: dict[int, int] = {}
        state_parent_sm: dict[int, int] = {}
        sms_out: list[dict[str, Any]] = []
        for idx, fid in enumerate(sm_ids):
            body = docs[fid][1]
            sname = re.search(r"m_Name:\s*([^\n]+)", body)
            def_s = re.search(r"m_DefaultState:\s*\{fileID:\s*(-?\d+)", body)
            cs = re.search(r"m_ChildStates:\s*(.*?)(?=\n  m_ChildStateMachines:)", body, flags=re.S)
            if cs:
                for sid in re.findall(r"m_State:\s*\{fileID:\s*(-?\d+)", cs.group(1)):
                    if sid in state_index:
                        state_parent_sm[state_index[sid]] = idx
            csm = re.search(r"m_ChildStateMachines:\s*(.*?)(?=\n  m_AnyStateTransitions:)", body, flags=re.S)
            if csm:
                for sub_id in re.findall(r"m_StateMachine:\s*\{fileID:\s*(-?\d+)", csm.group(1)):
                    if sub_id in sm_index:
                        parent_sm[sm_index[sub_id]] = idx

            entry_t: list[dict[str, Any]] = []
            em = re.search(r"m_EntryTransitions:\s*(.*?)(?=\n  m_StateMachineTransitions:)", body, flags=re.S)
            if em and em.group(1).strip() != "[]":
                for tid in re.findall(r"fileID:\s*(-?\d+)", em.group(1)):
                    tr = parse_transition(tid, True)
                    if tr:
                        entry_t.append(tr)

            any_t: list[dict[str, Any]] = []
            am = re.search(r"m_AnyStateTransitions:\s*(.*?)(?=\n  m_EntryTransitions:)", body, flags=re.S)
            if am and am.group(1).strip() != "[]":
                for tid in re.findall(r"fileID:\s*(-?\d+)", am.group(1)):
                    tr = parse_transition(tid, False)
                    if tr:
                        any_t.append(tr)

            sm_trans: dict[str, list[dict[str, Any]]] = {}
            smt = re.search(r"m_StateMachineTransitions:\s*(.*?)(?=\n  m_StateMachineBehaviours:)", body, flags=re.S)
            if smt and smt.group(1).strip() != "{}":
                for sub_blk in re.split(r"\n  - first:\s*\{fileID:\s*", smt.group(1)):
                    fm = re.match(r"(-?\d+)\}", sub_blk)
                    if not fm:
                        continue
                    sub_fid = fm.group(1)
                    if sub_fid not in sm_index:
                        continue
                    sec = sub_blk.split("second:", 1)[1] if "second:" in sub_blk else ""
                    trs = []
                    for tid in re.findall(r"fileID:\s*(-?\d+)", sec):
                        tr = parse_transition(tid, True)
                        if tr:
                            trs.append(tr)
                    if trs:
                        sm_trans[str(sm_index[sub_fid])] = trs

            drivers, disable_loco = parse_behaviours_list(body, docs)
            rec: dict[str, Any] = {
                "name": sname.group(1).strip().strip("'\"") if sname else f"SM_{idx}",
                "default_state": state_index.get(def_s.group(1)) if def_s else None,
            }
            if entry_t:
                rec["entry"] = entry_t
            if any_t:
                rec["any"] = any_t
            if sm_trans:
                rec["sm_exit"] = sm_trans
            if drivers:
                rec["drivers"] = drivers
            if disable_loco is not None:
                rec["disable_loco"] = disable_loco
            sms_out.append(rec)

        for child_idx, par_idx in parent_sm.items():
            sms_out[child_idx]["parent"] = par_idx

        states_out: list[dict[str, Any]] = []
        for idx, fid in enumerate(state_ids):
            body = docs[fid][1]
            sname = re.search(r"m_Name:\s*([^\n]+)", body)
            spd = re.search(r"m_Speed:\s*([0-9.eE+-]+)", body)
            mot = re.search(r"m_Motion:\s*\{[^}]*guid:\s*([0-9a-f]{32})", body)
            clip_dur = clip_durations.get(mot.group(1), 0.01667) if mot else 0.01667
            speed = round(float(spd.group(1)), 5) if spd else 1.0
            trs: list[dict[str, Any]] = []
            tm = re.search(r"m_Transitions:\s*(.*?)(?=\n  m_StateMachineBehaviours:)", body, flags=re.S)
            if tm and tm.group(1).strip() != "[]":
                for tid in re.findall(r"fileID:\s*(-?\d+)", tm.group(1)):
                    tr = parse_transition(tid, False)
                    if tr:
                        trs.append(tr)
            drivers, disable_loco = parse_behaviours_list(body, docs)
            srec: dict[str, Any] = {
                "name": sname.group(1).strip().strip("'\"") if sname else f"S_{idx}",
                "sm": state_parent_sm.get(idx, 0),
            }
            if abs(speed - 1.0) > 1e-5:
                srec["speed"] = speed
            if abs(clip_dur - 0.01667) > 1e-4:
                srec["clip_s"] = clip_dur
            if trs:
                srec["trans"] = trs
            if drivers:
                srec["drivers"] = drivers
            if disable_loco is not None:
                srec["disable_loco"] = disable_loco
            states_out.append(srec)

        layers_out.append(
            {
                "name": lname,
                "root_sm": 0,
                "sms": sms_out,
                "states": states_out,
            }
        )

    return {"parameters": params, "layers": layers_out}


# Packages and the exact non-WD controllers/menus/parameter assets to extract.
PACKAGE_SPECS = [
    {
        "system_id": "gogoloco_1_8_6",
        "package": "GoLoco.v.1.8.6w.unitypackage",
        "params_asset": "Assets/GoGo/GoLoco/MainMenu/GoAllParameters.asset",
        "menu_asset": "Assets/GoGo/GoLoco/MainMenu/GoAllMainMenu.asset",
        "controllers": [
            ("Assets/GoGo/GoLoco/Controllers/GoLocoBase.controller", {"Locomotion", "Poses"}),
            ("Assets/GoGo/GoLoco/Controllers/GoLocoAction.controller", {"Parameters Regulator", "Timer Regulator"}),
        ],
    },
    {
        "system_id": "gogoloco_1_8_6_beyond",
        "package": "GoLoco.v.1.8.6w.unitypackage",
        "params_asset": "Assets/GoGo/GoLoco/MainMenu/GoBeyondParameters.asset",
        "menu_asset": "Assets/GoGo/GoLoco/MainMenu/GoBeyondMainMenu.asset",
        "inherits_layers": "gogoloco_1_8_6",
        "controllers": [
            ("Assets/GoGo/GoLoco/Controllers/GoLocoFXBeyond.controller", {"Go/Beyond"}),
        ],
    },
    {
        "system_id": "gogoloco_1_8_3",
        "package": "NSFW.Locomotion-v1.8.3-NSFW-1.1.1-Full.unitypackage",
        "params_asset": "Assets/GoGo/NSFW Locomotion/MainMenu/GoAllParameters.asset",
        "menu_asset": "Assets/GoGo/NSFW Locomotion/MainMenu/GoAllMainMenu.asset",
        "controllers": [
            ("Assets/GoGo/NSFW Locomotion/Controllers/GoLocoBase.controller", {"Locomotion", "Poses"}),
            ("Assets/GoGo/NSFW Locomotion/Controllers/GoLocoAction.controller", {"Parameters Regulator", "Timer Regulator"}),
        ],
    },
    {
        "system_id": "locofix_v7",
        "package": "locofix-v7-00.unitypackage",
        "params_asset": "Assets/LocomotionFIX/Menu/LocoFix Parameters Float.asset",
        "menu_asset": "Assets/LocomotionFIX/Menu/LocoFix Menu Float.asset",
        "controllers": [
            ("Assets/LocomotionFIX/controllers/LocomotionFixV7.controller", {"Locomotion", "Floating", "Posinglogic", "reinit"}),
        ],
    },
    {
        "system_id": "locofix_v6",
        "package": "LocomotionFix_V6-02.unitypackage",
        "params_asset": "Assets/LocomotionFIX/Menu/LocoFix Parameters Float.asset",
        "menu_asset": "Assets/LocomotionFIX/Menu/LocoFix Menu Float.asset",
        "controllers": [
            ("Assets/LocomotionFIX/controllers/LocomotionFixV6.controller", {"Locomotion", "Floating", "Posinglogic", "reinit"}),
        ],
    },
    {
        "system_id": "nirvash_laydown_v10",
        "package": "Laydown.Animation-Action-v10.-.Multi.-.Nirvash.unitypackage",
        "params_asset": "Assets/Laydown/VRC Menu and Param/Params_Laydown.asset",
        "menu_asset": "Assets/Laydown/VRC Menu and Param/SubMenu_Laydown.asset",
        "controllers": [
            ("Assets/Laydown/ActionLayer_Laydown_Pose-Multiple.controller", {"Laydown", "Locomotion", "Reset View"}),
        ],
    },
]


def extract_all(prefabs_dir: str) -> dict[str, Any]:
    pkg_cache: dict[str, tuple[dict[str, str], dict[str, bytes], dict[str, float]]] = {}

    def get_pkg(pkg_name: str) -> tuple[dict[str, str], dict[str, bytes], dict[str, float]]:
        if pkg_name not in pkg_cache:
            full = os.path.join(prefabs_dir, pkg_name)
            paths, blobs = load_unitypackage(full)
            clips = {
                guid: parse_clip_duration(blobs[guid])
                for guid, p in paths.items()
                if p.endswith(".anim") and guid in blobs
            }
            pkg_cache[pkg_name] = (paths, blobs, clips)
        return pkg_cache[pkg_name]

    systems_out: dict[str, Any] = {}
    for spec in PACKAGE_SPECS:
        pkg_path = os.path.join(prefabs_dir, spec["package"])
        if not os.path.isfile(pkg_path):
            print(f"warning: missing package {pkg_path}", file=sys.stderr)
            continue
        paths, blobs, clips = get_pkg(spec["package"])
        path_to_guid = {p: g for g, p in paths.items()}

        expr_params = []
        p_guid = path_to_guid.get(spec["params_asset"])
        if p_guid and p_guid in blobs:
            expr_params = parse_expression_parameters(blobs[p_guid])

        menu_controls = []
        m_guid = path_to_guid.get(spec["menu_asset"])
        if m_guid:
            menu_controls = parse_expressions_menu(m_guid, paths, blobs)

        merged_params: dict[str, dict[str, Any]] = {}
        merged_layers: list[dict[str, Any]] = []
        for ctrl_path, layers_filter in spec["controllers"]:
            c_guid = path_to_guid.get(ctrl_path)
            if not (c_guid and c_guid in blobs):
                print(f"warning: missing controller {ctrl_path} in {spec['package']}", file=sys.stderr)
                continue
            parsed = parse_controller(blobs[c_guid], clips, layers_filter)
            for p in parsed["parameters"]:
                merged_params.setdefault(p["name"], p)
            ctrl_short = os.path.basename(ctrl_path).removesuffix(".controller")
            for layer in parsed["layers"]:
                layer["controller"] = ctrl_short
                merged_layers.append(layer)

        entry: dict[str, Any] = {
            "source_package": spec["package"],
            "expression_parameters": expr_params,
            "menu_controls": menu_controls,
            "animator_parameters": list(merged_params.values()),
            "layers": merged_layers,
        }
        if "inherits_layers" in spec:
            entry["inherits_layers"] = spec["inherits_layers"]
        systems_out[spec["system_id"]] = entry

    return {"version": 1, "systems": systems_out}


def main() -> int:
    ap = argparse.ArgumentParser(description="Extract VRChat locomotion controller logic from .unitypackage files.")
    ap.add_argument(
        "--prefabs-dir",
        default=r"H:\metaverse\ORBITERS\locomotion prefabs",
        help="Folder containing locomotion .unitypackage files.",
    )
    ap.add_argument(
        "--out-controllers",
        default="",
        help="Output path for compact controller-logic JSON used by the animator simulator.",
    )
    ap.add_argument("--report", action="store_true", help="Print extraction summary to stdout.")
    args = ap.parse_args()

    extracted = extract_all(args.prefabs_dir)
    if args.out_controllers:
        os.makedirs(os.path.dirname(os.path.abspath(args.out_controllers)), exist_ok=True)
        with open(args.out_controllers, "w", encoding="utf-8", newline="\n") as f:
            json.dump(extracted, f, separators=(",", ":"), ensure_ascii=False)
            f.write("\n")
        size_kb = os.path.getsize(args.out_controllers) / 1024.0
        print(f"wrote {args.out_controllers} ({size_kb:.1f} KiB)")

    if args.report:
        for sid, data in extracted["systems"].items():
            layers = [(l["controller"], l["name"], len(l["states"]), len(l["sms"])) for l in data["layers"]]
            saved = [p["name"] for p in data["expression_parameters"] if p["saved"]]
            synced = [p["name"] for p in data["expression_parameters"] if p["synced"]]
            print(f"\n=== {sid} ({data['source_package']}) ===")
            print(f"  expr_params={len(data['expression_parameters'])}, saved={saved}, synced={synced}")
            print(f"  menu_controls={len(data['menu_controls'])}")
            print(f"  layers={layers}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
