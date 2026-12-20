''
    def diagnosed(request, serving, observe):
        # The same assertion, with what the query answered and what the serving pod logged.
        try:
            return eventually(observe)
        except AssertionError as failure:
            status, reply, _ = finish_query(request)
            log = machine.succeed("kubectl logs pod/" + serving["metadata"]["name"] + " --tail=-1")
            events = [line for line in log.splitlines()
                      if "result boundary" in line or "charged against the source budget" in line
                      or "wants other nodes" in line]
            raise AssertionError({"condition": str(failure), "status": status, "reply": reply,
                                  "serving events": events}) from failure
''
