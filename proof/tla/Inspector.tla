---- MODULE Inspector ----
EXTENDS Naturals

CONSTANT MaxGeneration, MatchGeneration

VARIABLES generation, job, worker, slot, unread, rendered

vars == <<generation, job, worker, slot, unread, rendered>>

OpenJobs == {"A", "B"}
Outcomes == {"ok", "error"}
NoRead == <<0, "">>
NoReply == <<0, "", "">>
Selection == <<generation, job>>
ReplyTicket(reply) == <<reply[1], reply[2]>>
Tickets == (1..MaxGeneration) \X OpenJobs
Replies == (1..MaxGeneration) \X OpenJobs \X Outcomes

Init ==
    /\ generation = 0
    /\ job = ""
    /\ worker = NoRead
    /\ slot = NoReply
    /\ unread = FALSE
    /\ rendered = NoReply

\* A selection is a session, including reopening or reselecting the same job
\* after leaving it. One transition replaces the target and clears the view.
Select ==
    /\ generation < MaxGeneration
    /\ \E nextJob \in OpenJobs \cup {""} :
        /\ nextJob # job
        /\ job' = nextJob
    /\ generation' = generation + 1
    /\ rendered' = NoReply
    /\ UNCHANGED <<worker, slot, unread>>

StartRead ==
    /\ job \in OpenJobs
    /\ worker = NoRead
    /\ worker' = Selection
    /\ UNCHANGED <<generation, job, slot, unread, rendered>>

\* Cancellation is optional. An old call may finish before cancellation wins.
AbortRead ==
    /\ worker # NoRead
    /\ worker # Selection
    /\ worker' = NoRead
    /\ UNCHANGED <<generation, job, slot, unread, rendered>>

FinishRead ==
    /\ worker # NoRead
    /\ \E outcome \in Outcomes : slot' = <<worker[1], worker[2], outcome>>
    /\ worker' = NoRead
    /\ unread' = TRUE
    /\ UNCHANGED <<generation, job, rendered>>

Accepts(reply) ==
    /\ job \in OpenJobs
    /\ IF MatchGeneration THEN ReplyTicket(reply) = Selection
                           ELSE reply[2] = job

Consume ==
    /\ unread
    /\ unread' = FALSE
    /\ rendered' = IF Accepts(slot) THEN slot ELSE rendered
    /\ UNCHANGED <<generation, job, worker, slot>>

\* The idle closed inspector keeps no worker request and adds no receipt.
WaitClosed ==
    /\ job = ""
    /\ worker = NoRead
    /\ ~unread
    /\ UNCHANGED vars

Next == Select \/ StartRead \/ AbortRead \/ FinishRead \/ Consume \/ WaitClosed

Spec ==
    /\ Init
    /\ [][Next]_vars
    /\ WF_vars(StartRead)
    /\ WF_vars(FinishRead)
    /\ WF_vars(Consume)

WellTyped ==
    /\ generation \in 0..MaxGeneration
    /\ job \in OpenJobs \cup {""}
    /\ worker \in Tickets \cup {NoRead}
    /\ slot \in Replies \cup {NoReply}
    /\ unread \in BOOLEAN
    /\ rendered \in Replies \cup {NoReply}

IssuedBeforeUse ==
    /\ worker[1] <= generation
    /\ slot[1] <= generation
    /\ rendered[1] <= generation
    /\ unread => slot # NoReply

ViewOwnsSelection ==
    \/ rendered = NoReply
    \/ /\ job \in OpenJobs
       /\ ReplyTicket(rendered) = Selection

PublicationOwnsWorker ==
    (slot' # slot \/ (~unread /\ unread')) =>
    /\ worker # NoRead
    /\ ReplyTicket(slot') = worker
    /\ worker' = NoRead

PublishedFromWorker == [][PublicationOwnsWorker]_vars

\* A stable open selection eventually has a rendered receipt, including an
\* error if the scheduler remains unavailable.
CurrentEventuallyRendered ==
    \A ticket \in Tickets :
        (<>[](Selection = ticket)) => (<>[](ReplyTicket(rendered) = ticket))

\* A pending current receipt is rendered if it survives coalescing and the
\* selection stays open on its ticket.
CurrentReceiptResolves ==
    \A reply \in Replies :
        (unread /\ slot = reply /\ ReplyTicket(reply) = Selection)
        ~> (rendered = reply \/ slot # reply \/ ReplyTicket(reply) # Selection)

====
