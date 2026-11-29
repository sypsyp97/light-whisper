-------------------------- MODULE CudaRecovery --------------------------
EXTENDS Naturals
CONSTANT Fault
VARIABLES cause, backend, timer, active, lastId, idleDue, available, guard
vars == <<cause, backend, timer, active, lastId, idleDue, available, guard>>

\* Begin immediately after the CPU fallback succeeds.
Init == /\ cause \in {"alloc", "permanent", "absent"}
        /\ backend = "cpu"
        /\ timer = IF cause = "alloc" \/ Fault = "permanent" THEN "waiting" ELSE "off"
        /\ active = FALSE /\ lastId = 0 /\ idleDue = FALSE
        /\ available \in BOOLEAN /\ guard = "ok"

\* Expire represents crossing the whole 30-second deadline, never a single poll.
Expire == /\ timer = "waiting" /\ timer' = "due"
          /\ UNCHANGED <<cause, backend, active, lastId, idleDue, available, guard>>
BecomeAvailable == /\ ~available /\ available' = TRUE
                   /\ UNCHANGED <<cause, backend, timer, active, lastId, idleDue, guard>>
IdleDeadline == /\ backend # "suspended" /\ ~active /\ ~idleDue /\ idleDue' = TRUE
                /\ UNCHANGED <<cause, backend, timer, active, lastId, available, guard>>
Start == /\ backend # "suspended" /\ lastId < 2
         /\ lastId' = lastId + 1 /\ active' = TRUE /\ idleDue' = FALSE
         /\ UNCHANGED <<cause, backend, timer, available, guard>>
Finish == /\ active /\ active' = FALSE
          /\ UNCHANGED <<cause, backend, timer, lastId, idleDue, available, guard>>
Suspend == /\ idleDue /\ ~active /\ backend # "suspended"
           /\ backend' = "suspended" /\ timer' = "off" /\ idleDue' = FALSE
           /\ UNCHANGED <<cause, active, lastId, available, guard>>
Retry == /\ backend = "cpu" /\ Fault # "no-wakeup"
         /\ (timer = "due" \/ (Fault = "early" /\ timer = "waiting"))
         /\ (~active \/ Fault = "active") /\ (~idleDue \/ Fault = "priority")
         /\ backend' = IF available THEN "cuda" ELSE IF Fault = "drop" THEN "lost" ELSE "cpu"
         /\ timer' = IF available THEN "off" ELSE IF Fault = "spin" THEN "due" ELSE "waiting"
         /\ lastId' = IF Fault = "reset" THEN 0 ELSE lastId
         /\ guard' = CASE cause # "alloc" -> "permanent"
                        [] active -> "active"
                        [] idleDue -> "priority"
                        [] timer # "due" -> "early"
                        [] lastId' # lastId -> "reset"
                        [] ~available /\ backend' # "cpu" -> "drop"
                        [] ~available /\ timer' # "waiting" -> "spin"
                        [] OTHER -> "ok"
         /\ UNCHANGED <<cause, active, idleDue, available>>
Next == Expire \/ BecomeAvailable \/ IdleDeadline \/ Start \/ Finish \/ Suspend \/ Retry
Spec == Init /\ [][Next]_vars /\ WF_vars(Expire) /\ WF_vars(Retry) /\ WF_vars(Suspend)
SafeRetry == guard = "ok"
\* No new requests or suspension, CUDA available continuously: eventually upgrade.
Progress == (<>[](cause = "alloc" /\ available /\ ~active /\ ~idleDue /\ backend # "suspended"))
            => <>[](backend = "cuda")
========================================================================
