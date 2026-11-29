-------------------------- MODULE DeviceProtocol --------------------------
EXTENDS Naturals
CONSTANT Fault
VARIABLES phase, now, due, interval, last, result, provider, submitted
vars == <<phase, now, due, interval, last, result, provider, submitted>>

\* Finite seconds. Both providers use a bounded monotonic polling deadline.
Deadline == 9
Init == /\ provider \in {"grok", "codex"}
        /\ phase = "issued" /\ now = 0 /\ due = (IF provider = "grok" THEN 1 ELSE 0) /\ interval = 1
        /\ last = "none" /\ result = "none" /\ submitted = "original"

\* publish_challenge / claim_challenge compare the issued binding.
Claim == /\ phase = "issued" /\ submitted' \in {"original", "changed"}
         /\ phase' = IF submitted' = "original" \/ Fault = "unbound"
                     THEN "waiting" ELSE "finished"
         /\ UNCHANGED <<now,due,interval,last,result,provider>>

Tick == /\ phase \in {"waiting","request"} /\ now < Deadline
        /\ now' = now + 1 /\ UNCHANGED <<phase,due,interval,last,result,provider,submitted>>

\* next_poll_timeout: wait until due, then recheck remaining lifetime.
Post == /\ phase = "waiting"
        /\ (now >= due \/ Fault = "early")
        /\ (now < Deadline \/ Fault = "latePost")
        /\ phase' = "request"
        /\ UNCHANGED <<now,due,interval,last,result,provider,submitted>>

\* reqwest timeout bounds header and response body reading.
Answers == {"pending","slow","denied","success"}
Receive == /\ phase = "request" /\ (now < Deadline \/ Fault = "lateBody")
           /\ last' \in Answers
           /\ interval' = IF last' = "slow" /\ Fault # "noBackoff" THEN interval+5 ELSE interval
           /\ due' = now + interval'
           /\ phase' = IF last' \in {"pending","slow"} \/
                          (provider = "codex" /\ last' = "denied" /\ Fault = "ignoreDenied")
                       THEN "waiting" ELSE "finished"
           /\ result' = IF last' = "success" THEN "authorized" ELSE "none"
           /\ UNCHANGED <<now,provider,submitted>>

Expire == /\ phase \in {"waiting","request"} /\ now = Deadline
          /\ phase' = "finished" /\ result' = "expired"
          /\ UNCHANGED <<now,due,interval,last,provider,submitted>>
Next == Claim \/ Tick \/ Post \/ Receive \/ Expire \/ (phase = "finished" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars

BoundData == phase \in {"waiting","request"} => submitted = "original"
PollOnTime == [][Post => now >= due /\ now < Deadline]_vars
ResponseOnTime == result = "authorized" => now < Deadline
SlowDown == [][Receive /\ last' = "slow" => interval' >= interval+5]_vars
DeniedStops == last = "denied" => phase = "finished"
=============================================================================
