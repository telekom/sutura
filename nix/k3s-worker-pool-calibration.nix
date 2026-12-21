''
with subtest("roomy reference and source-read refusal under the heaviest leg"):
    config = copy.deepcopy(get("configmap/sutura-config"))
    # Keep the exact base bytes; only the environment topology is erased.
    config["metadata"] = {"name": "reference-config"}
    config["data"]["development.yaml"] = json.dumps({"server": {"nodes": None}})
    apply(config)
    assert get("configmap/reference-config")["data"]["base.yaml"] == get("configmap/sutura-config")["data"]["base.yaml"]
    evidence["config"] = {name: get("configmap/" + name)["data"] for name in ["sutura-config", "reference-config"]}

    def calibration_request(ceiling, label, record):
        bounded = reference(ceiling)
        before = identity(bounded)
        ceiling_env = [e["value"] for e in bounded["spec"]["containers"][0]["env"] if e["name"] == CEILING_KEY]
        status, reply, _ = finish_query(start_query(label, question(), bounded["status"]["podIP"], correlation=label))
        log = machine.succeed("kubectl logs pod/reference --tail=-1")
        after = identity(get("pod/reference"))
        record.update({"ceiling": ceiling, "status": status, "reply": reply,
                       "pod": before, "after": after, "ceiling_env": ceiling_env,
                       "correlation": label, "log": log})
        assert after == before and before["ready"] and before["restarts"] == [0], record
        assert ceiling_env == [str(record["ceiling"])], record
        boundaries = []
        for line in log.splitlines():
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if (isinstance(event, dict) and event.get("target") == "sutura_app::federated" and
                    event.get("msg") == "[REQUEST - EVENT] federated execution reached the result boundary"):
                boundaries.append(event)
        record["boundaries"] = boundaries
        assert len(boundaries) == 1, record
        event = boundaries[0]
        assert (event.get("correlation"), event.get("method"), event.get("route"),
                event.get("metric"), event.get("grain")) == (label, "POST", "/v1/query", "total_large", "month"), record
        record["phase"] = event.get("phase")
        return status, reply, record["phase"]

    evidence["roomy"] = {}
    status, reply, phase = calibration_request(512 * 1024 * 1024, "calibration-roomy", evidence["roomy"])
    assert status == 200 and phase == "answer", evidence["roomy"]
    runtime_images = evidence["roomy"]["pod"]["images"]
    for line in evidence["roomy"]["log"].splitlines():
        if "charged against the source budget" in line:
            print("roomy legs charged:", line)
    evidence["roomy"]["answer"] = exact(reply)
    # Every leg is charged against the source budget as it is read. The roomy run measures the
    # heaviest leg's charge and the combine's total over the legs. The common ceiling is 15% above
    # the heaviest charge, so every source read fits. The total must sit between two and three
    # shares of `across_above`, which is what puts exactly two other nodes in demand: a CI run
    # measured 39,278,056 bytes against 31,457,280 and 47,185,920 for 15 MiB, which is 24.9% above
    # the lower edge and 16.8% under the upper edge (7,907,864 bytes, 20.1% of the total). The
    # combine's own need was measured under the heaviest charge on eleven shapes in a scratch run
    # that is not committed, so it cannot be reproduced from the tree. A single node is therefore
    # refused at the source read: the reference runs 10% under the heaviest charge, 413 at the leg.
    # This venue no longer shows the worker pool answering a question that one node refuses at the
    # same ceiling.
    import re
    charged = []
    for line in evidence["roomy"]["log"].splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict) and "charged against the source budget" in str(event.get("msg")):
            charged.append(event)
    assert len(charged) == 1, evidence["roomy"]
    figures = lambda value: [int(n) for n in re.findall(r"\d+", str(value))]
    event = charged[0]
    legs_bytes = int(event["legs_bytes"])
    charges = figures(event["fact_charged"]) + figures(event["second_fact_charged"]) + figures(event["lookups_charged"])
    heaviest = max(charges)
    ceiling = heaviest * 115 // 100 + 1
    refused_at = heaviest * 90 // 100
    evidence["measured"] = {"charges": charges, "heaviest": heaviest, "legs_bytes": legs_bytes,
                            "ceiling": ceiling, "refused_at": refused_at, "across_above": ACROSS_ABOVE}
    print("worker-pool measured legs:", evidence["measured"])
    assert 2 * ACROSS_ABOVE < legs_bytes <= 3 * ACROSS_ABOVE, evidence["measured"]
    bounded = {}
    evidence["calibration"] = [bounded]
    status, reply, phase = calibration_request(refused_at, "calibration-bounded", bounded)
    assert bounded["pod"]["images"] == runtime_images, bounded
    assert status == 413 and reply.get("reason", {}).get("code") == "result_too_large", bounded
    assert str(refused_at) in reply["reason"]["detail"], bounded
    assert phase == "leg", bounded
    assert identity(get("pod/reference"))["restarts"] == [0]
    evidence["ceiling"] = ceiling
    print("worker-pool common ceiling (bytes):", ceiling)
    machine.succeed("kubectl delete pod reference --wait=true")
    set_ceiling("sutura", ceiling)
    set_ceiling("sutura-workers", ceiling)
    serving = one(SERVING)
''
