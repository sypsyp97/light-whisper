--------------------------- MODULE GrokRefresh ---------------------------
EXTENDS Integers
CONSTANT Policy
VARIABLES phase, status, body, saved
vars == <<phase, status, body, saved>>

Statuses == {400, 401, 403, 408, 429, 500, 503}
Bodies == {"grant", "refresh", "description", "other", "malformed"}
Terminal == status \in {400, 401} /\ body \in {"grant", "refresh"}

Init == /\ phase = "request" /\ saved = TRUE
        /\ status = 0 /\ body = "unset"

\* refresh_tokens_at reads the status and body from one response.
Receive == /\ phase = "request" /\ phase' = "response"
           /\ status' \in Statuses /\ body' \in Bodies /\ UNCHANGED saved

\* refresh_session handles RefreshFailure under the refresh lock.
\* One current session, matching operation and successful storage writes.
Finish == /\ phase = "response" /\ phase' = "done"
          /\ saved' = ~(CASE Policy = "allClient" -> status < 500 /\ status # 429
                         [] Policy = "ignoreStatus" -> body \in {"grant", "refresh"}
                         [] Policy = "neverClear" -> FALSE
                         [] OTHER -> Terminal)
          /\ UNCHANGED <<status, body>>

Next == Receive \/ Finish \/ (phase = "done" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars
Preserve == phase = "done" /\ ~Terminal => saved
Clear == phase = "done" /\ Terminal => ~saved
=============================================================================
