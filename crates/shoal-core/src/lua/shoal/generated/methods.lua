-- Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
---@class shoal.Error
---@field code? string The failure code of a Shoal failure, such as `not_found`.
---@field message string
---@field details? shoal.Details What a client acts on, such as the approval request.
---@field rpc_code integer The JSON-RPC error code.

---What sends the methods' requests. `request` sends one and passes the
---JSON-RPC error and result through `decode`. With a callback, it calls
---the callback once with what `decode` returns, `(err, result)`. A call
---returns what `request` returns: `require("shoal")` gives the request
---with a callback, and the result inside `shoal.async`.
---@class shoal.Runtime
---@field request fun(method: string, params: table, decode: fun(err: table?, result: any): (shoal.Error?, any), callback?: function, notification?: {method: string, handler: function}): any

---Turn a JSON-RPC error into a `shoal.Error`.
---@param err table
---@return shoal.Error
local function failure(err)
    local data = err.data
    if type(data) ~= "table" or err.code ~= 1 then
        data = {}
    end
    return { code = data.code, message = err.message, details = data.details, rpc_code = err.code }
end

---@param err table?
---@param result any
local function decode(err, result)
    if err ~= nil then
        return failure(err), nil
    end
    return nil, result
end

---Bind each method to `runtime`, whose `request` sends one request and
---delivers what `decode` makes of its response.
---@param runtime shoal.Runtime
return function(runtime)
    local request = runtime.request
    local api = {}

    ---Agree on the public protocol before any other request. A protocol other
    ---than the server's fails with `protocol_mismatch`, naming both.
    ---@param opts {client: string, protocol: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Initialized?)
    ---@return shoal.Initialized|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.initialize = function(opts, callback)
        opts = opts or {}
        local params = {
            client = opts.client,
            protocol = opts.protocol,
        }
        return request("shoal/initialize", params, decode, callback)
    end
    api.agents = {}

    ---List the agents running on this machine in the spaces the caller reads,
    ---with the turn state each reported last.
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.RunningAgent[]?)
    ---@return shoal.RunningAgent[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.agents.list = function(opts, callback)
        opts = opts or {}
        local params = {
        }
        return request("shoal/agents/list", params, decode, callback)
    end

    ---Cancel the running turn of a space's agent, which keeps running and
    ---waits for its next prompt. With `expected`, only while the agent still
    ---runs that turn for that thread; otherwise fail with `not_found` and leave
    ---the agent running. Stopping the agent and cancelling a request are other
    ---operations.
    ---@param space shoal.SpaceSelector
    ---@param opts? {expected?: shoal.Expected}
    ---@param callback? fun(err: shoal.Error?, result: shoal.InterruptedTurns?)
    ---@return shoal.InterruptedTurns|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.agents.interrupt = function(space, opts, callback)
        opts = opts or {}
        local params = {
            space = space,
            expected = opts.expected,
        }
        return request("shoal/agents/interrupt", params, decode, callback)
    end
    api.alerts = {}

    ---List alerts, oldest first: those `of` names, else the caller's own
    ---space's, or the user's for a caller without one. A listing of one
    ---party's alerts marks those it shows read, unless `keep_unread`.
    ---@param opts? {keep_unread?: boolean, limit?: integer, of?: shoal.AlertsOf, unread?: boolean}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Alert[]?)
    ---@return shoal.Alert[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.alerts.list = function(opts, callback)
        opts = opts or {}
        local params = {
            keep_unread = opts.keep_unread,
            limit = opts.limit,
            of = opts.of,
            unread = opts.unread,
        }
        return request("shoal/alerts/list", params, decode, callback)
    end

    ---Send an alert: a one-way notice, with files attached by path, which a
    ---relative path names from the client's working directory.
    ---@param opts {text: string, attach?: shoal.NewFile[], from?: shoal.SpaceSelector, to?: shoal.Recipients, wake?: boolean}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Sent?)
    ---@return shoal.Sent|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.alerts.send = function(opts, callback)
        opts = opts or {}
        local params = {
            text = opts.text,
            attach = opts.attach,
            from = opts.from,
            to = opts.to,
            wake = opts.wake,
        }
        return request("shoal/alerts/send", params, decode, callback)
    end

    ---Clear the user's alerts.
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Cleared?)
    ---@return shoal.Cleared|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.alerts.clear = function(opts, callback)
        opts = opts or {}
        local params = {
        }
        return request("shoal/alerts/clear", params, decode, callback)
    end

    ---Withdraw an alert the caller sent, until its recipient reads it. The
    ---space it went to finds it on that space's machine.
    ---@param alert string
    ---@param opts? {from?: shoal.SpaceSelector, space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Alert?)
    ---@return shoal.Alert|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.alerts.withdraw = function(alert, opts, callback)
        opts = opts or {}
        local params = {
            alert = alert,
            from = opts.from,
            space = opts.space,
        }
        return request("shoal/alerts/withdraw", params, decode, callback)
    end
    api.approvals = {}

    ---List the pending approval requests the caller decides, or those of a
    ---space.
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ApprovalRequest[]?)
    ---@return shoal.ApprovalRequest[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.approvals.list = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
        }
        return request("shoal/approvals/list", params, decode, callback)
    end

    ---Read an approval request.
    ---@param request shoal.ApprovalSelector
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ApprovalRequest?)
    ---@return shoal.ApprovalRequest|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.approvals.show = function(request, opts, callback)
        opts = opts or {}
        local params = {
            request = request,
        }
        return request("shoal/approvals/show", params, decode, callback)
    end

    ---Approve a pending request the caller decides. A proposal opens with
    ---`title` and `body` in place of its own, and a label proposal with
    ---`name`, `color` and `description`; an approved command runs with
    ---the client's environment, without secrets. An approved push answers
    ---once it ran, with the request as its end decided it.
    ---@param request shoal.ApprovalSelector
    ---@param opts? {body?: string, color?: shoal.LabelColor, description?: string, name?: string, title?: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ApprovalRequest?)
    ---@return shoal.ApprovalRequest|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.approvals.approve = function(request, opts, callback)
        opts = opts or {}
        local params = {
            request = request,
            body = opts.body,
            color = opts.color,
            description = opts.description,
            name = opts.name,
            title = opts.title,
        }
        return request("shoal/approvals/approve", params, decode, callback)
    end

    ---Deny a pending request the caller decides, with `reason`, or as a
    ---duplicate of an issue or another request.
    ---@param request shoal.ApprovalSelector
    ---@param opts? {duplicate_of?: shoal.Duplicate, reason?: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ApprovalRequest?)
    ---@return shoal.ApprovalRequest|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.approvals.deny = function(request, opts, callback)
        opts = opts or {}
        local params = {
            request = request,
            duplicate_of = opts.duplicate_of,
            reason = opts.reason,
        }
        return request("shoal/approvals/deny", params, decode, callback)
    end

    ---Pass a request the caller would decide to the next party above that may
    ---decide it, as the space `space`, else the caller's own.
    ---@param request shoal.ApprovalSelector
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ApprovalRequest?)
    ---@return shoal.ApprovalRequest|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.approvals.escalate = function(request, opts, callback)
        opts = opts or {}
        local params = {
            request = request,
            space = opts.space,
        }
        return request("shoal/approvals/escalate", params, decode, callback)
    end

    ---Withdraw a pending request that the caller's space, or a space below
    ---it, made.
    ---@param request shoal.ApprovalSelector
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ApprovalRequest?)
    ---@return shoal.ApprovalRequest|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.approvals.withdraw = function(request, opts, callback)
        opts = opts or {}
        local params = {
            request = request,
        }
        return request("shoal/approvals/withdraw", params, decode, callback)
    end
    api.assignments = {}

    ---Record that a space's work is finished at its HEAD, which tells its
    ---coordinator and closes its threads; the space `space`, else the
    ---caller's own. Files a relative path names from the client's working
    ---directory hand back what is longer than `summary`.
    ---@param opts? {attach?: shoal.NewFile[], cleanup?: boolean, integrated?: boolean, keep_demos?: boolean, space?: shoal.SpaceSelector, summary?: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Completion?)
    ---@return shoal.Completion|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.assignments.done = function(opts, callback)
        opts = opts or {}
        local params = {
            attach = opts.attach,
            cleanup = opts.cleanup,
            integrated = opts.integrated,
            keep_demos = opts.keep_demos,
            space = opts.space,
            summary = opts.summary,
        }
        return request("shoal/assignments/done", params, decode, callback)
    end

    ---Withdraw a space's recorded completion and reopen the threads it
    ---closed; the space `space`, else the caller's own.
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Completion?)
    ---@return shoal.Completion|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.assignments.undo_done = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
        }
        return request("shoal/assignments/undo_done", params, decode, callback)
    end
    api.edits = {}

    ---List the edits Shoal attributed in a space's worktree, the latest
    ---first, with the agent, command or person that made each and the thread
    ---it was for.
    ---@param opts? {since?: integer, space?: shoal.SpaceSelector, thread?: shoal.ThreadSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Edit2[]?)
    ---@return shoal.Edit2[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.edits.list = function(opts, callback)
        opts = opts or {}
        local params = {
            since = opts.since,
            space = opts.space,
            thread = opts.thread,
        }
        return request("shoal/edits/list", params, decode, callback)
    end

    ---The edits of a space as `list` filters them, each with the lines it
    ---removed and added.
    ---@param opts? {since?: integer, space?: shoal.SpaceSelector, thread?: shoal.ThreadSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.EditDiff[]?)
    ---@return shoal.EditDiff[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.edits.diffs = function(opts, callback)
        opts = opts or {}
        local params = {
            since = opts.since,
            space = opts.space,
            thread = opts.thread,
        }
        return request("shoal/edits/diffs", params, decode, callback)
    end

    ---Make edits the caller's own, for the thread `thread` when given. A bare
    ---number names an edit of the space `space`, else of the caller's own.
    ---@param edits shoal.EditSelector[]
    ---@param opts? {space?: shoal.SpaceSelector, thread?: shoal.ThreadSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Edit2[]?)
    ---@return shoal.Edit2[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.edits.claim = function(edits, opts, callback)
        opts = opts or {}
        local params = {
            edits = edits,
            space = opts.space,
            thread = opts.thread,
        }
        return request("shoal/edits/claim", params, decode, callback)
    end

    ---Make edits someone else's, for no thread. A bare number names an edit
    ---of the space `space`, else of the caller's own.
    ---@param edits shoal.EditSelector[]
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Edit2[]?)
    ---@return shoal.Edit2[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.edits.unclaim = function(edits, opts, callback)
        opts = opts or {}
        local params = {
            edits = edits,
            space = opts.space,
        }
        return request("shoal/edits/unclaim", params, decode, callback)
    end
    api.progress = {}

    ---Read a space's progress: its status line, steps and blockers; the
    ---space `space`, else the caller's own.
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ProgressShowResult?)
    ---@return shoal.ProgressShowResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.progress.show = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
        }
        return request("shoal/progress/show", params, decode, callback)
    end

    ---Set a space's status line, one line in the agent's words, or clear it
    ---without `status`; the space `space`, else the caller's own.
    ---@param opts? {space?: shoal.SpaceSelector, status?: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ProgressSetStatusResult?)
    ---@return shoal.ProgressSetStatusResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.progress.set_status = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
            status = opts.status,
        }
        return request("shoal/progress/set_status", params, decode, callback)
    end

    ---Replace a space's plan with `steps`, in order; the space `space`, else
    ---the caller's own.
    ---@param steps shoal.NewStep[]
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ProgressSetStepsResult?)
    ---@return shoal.ProgressSetStepsResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.progress.set_steps = function(steps, opts, callback)
        opts = opts or {}
        local params = {
            steps = steps,
            space = opts.space,
        }
        return request("shoal/progress/set_steps", params, decode, callback)
    end

    ---Record what blocks a space, or one of its steps with `step`: an issue,
    ---PR or CI run by its selector or URL, or a space by its selector, with a
    ---one-line `reason`. The space `space`, else the caller's own.
    ---@param blocker string
    ---@param opts {reason: string, space?: shoal.SpaceSelector, step?: shoal.StepNumber}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ProgressAddBlockerResult?)
    ---@return shoal.ProgressAddBlockerResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.progress.add_blocker = function(blocker, opts, callback)
        opts = opts or {}
        local params = {
            blocker = blocker,
            reason = opts.reason,
            space = opts.space,
            step = opts.step,
        }
        return request("shoal/progress/add_blocker", params, decode, callback)
    end

    ---Remove a blocker of a space, or of one of its steps with `step`; the
    ---space `space`, else the caller's own.
    ---@param blocker string
    ---@param opts? {space?: shoal.SpaceSelector, step?: shoal.StepNumber}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ProgressRemoveBlockerResult?)
    ---@return shoal.ProgressRemoveBlockerResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.progress.remove_blocker = function(blocker, opts, callback)
        opts = opts or {}
        local params = {
            blocker = blocker,
            space = opts.space,
            step = opts.step,
        }
        return request("shoal/progress/remove_blocker", params, decode, callback)
    end
    api.sleep = {}

    ---Put a space's agent to sleep, or wake it; the space `space`, else the
    ---caller's own.
    ---@param mode shoal.SleepMode
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Slept?)
    ---@return shoal.Slept|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.sleep.set = function(mode, opts, callback)
        opts = opts or {}
        local params = {
            mode = mode,
            space = opts.space,
        }
        return request("shoal/sleep/set", params, decode, callback)
    end
    api.spaces = {}

    ---List the spaces on this machine the caller reads, or with `question`
    ---`control` those it controls, its own first, workspaces and chats alike.
    ---@param opts? {question?: shoal.Question}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Space[]?)
    ---@return shoal.Space[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.spaces.list = function(opts, callback)
        opts = opts or {}
        local params = {
            question = opts.question,
        }
        return request("shoal/spaces/list", params, decode, callback)
    end

    ---Inspect a space: its links, agents, leases and assignment, from the
    ---machine that runs it, or what that machine last reported while it is
    ---offline.
    ---@param space shoal.SpaceSelector
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.StatusReply?)
    ---@return shoal.StatusReply|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.spaces.status = function(space, opts, callback)
        opts = opts or {}
        local params = {
            space = space,
        }
        return request("shoal/spaces/status", params, decode, callback)
    end

    ---Resolve one selector, such as `s12/t3` or `pr42`, to the entity it names
    ---that the caller reads.
    ---@param selector shoal.Selector
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Resolved?)
    ---@return shoal.Resolved|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.spaces.resolve = function(selector, opts, callback)
        opts = opts or {}
        local params = {
            selector = selector,
            space = opts.space,
        }
        return request("shoal/spaces/resolve", params, decode, callback)
    end

    ---Resolve a page of what several selectors name together, such as
    ---`s12/t:open` and `pr`, each entity once.
    ---@param selectors shoal.Query[]
    ---@param opts? {after?: shoal.Selector, limit?: integer, space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Members?)
    ---@return shoal.Members|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.spaces.resolve_set = function(selectors, opts, callback)
        opts = opts or {}
        local params = {
            selectors = selectors,
            after = opts.after,
            limit = opts.limit,
            space = opts.space,
        }
        return request("shoal/spaces/resolve_set", params, decode, callback)
    end

    ---Resolve a selector of what the client's working directory is in: `.`
    ---for its innermost space, `..` for that space's parent, `s.`, `r.` for
    ---its repository, `m.` for its machine or `pr.` for its PR.
    ---@param current shoal.Current
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Resolved?)
    ---@return shoal.Resolved|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.spaces.resolve_current = function(current, opts, callback)
        opts = opts or {}
        local params = {
            current = current,
        }
        return request("shoal/spaces/resolve_current", params, decode, callback)
    end
    api.subscriptions = {}

    ---Follow the records of `topics`: the reply gives the subscription's ID,
    ---then `shoal/subscriptions/update` notifications bring a snapshot of
    ---every record and each change after it, in order. Spaces, their links and
    ---sessions are those the caller reads; threads, approval requests and
    ---alerts those of the spaces it controls.
    ---@param opts {topics: shoal.Topic[]}
    ---@param on_update fun(params: shoal.SubscriptionUpdate)
    ---@param callback? fun(err: shoal.Error?, result: shoal.Subscribed?)
    ---@return shoal.Subscribed|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.subscriptions.subscribe = function(opts, on_update, callback)
        opts = opts or {}
        local params = {
            topics = opts.topics,
        }
        return request("shoal/subscriptions/subscribe", params, decode, callback, { method = "shoal/subscriptions/update", handler = on_update })
    end

    ---Stop a subscription. No update for it follows the reply.
    ---@param subscription string
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: nil?)
    ---@return nil|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.subscriptions.unsubscribe = function(subscription, opts, callback)
        opts = opts or {}
        local params = {
            subscription = subscription,
        }
        return request("shoal/subscriptions/unsubscribe", params, decode, callback)
    end
    api.threads = {}

    ---List the threads of a space, else those of the spaces the caller
    ---controls.
    ---@param opts? {space?: shoal.SpaceSelector, state?: shoal.ThreadState}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Listing?)
    ---@return shoal.Listing|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.list = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
            state = opts.state,
        }
        return request("shoal/threads/list", params, decode, callback)
    end

    ---Read the inbox: the open threads that wait for the user.
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Listing?)
    ---@return shoal.Listing|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.inbox = function(opts, callback)
        opts = opts or {}
        local params = {
        }
        return request("shoal/threads/inbox", params, decode, callback)
    end

    ---Read a thread with its posts and the edits made for it.
    ---@param thread shoal.ThreadSelector
    ---@param opts? {}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.show = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
        }
        return request("shoal/threads/show", params, decode, callback)
    end

    ---Open a thread with the space `to`, else with the caller's coordinator,
    ---such as a request on code with `kind` `request` and `code`.
    ---@param opts {name: string, body?: string, code?: shoal.NewCodeRef[], from?: shoal.SpaceSelector, kind?: shoal.ThreadKind, severity?: shoal.FindingSeverity, to?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.open = function(opts, callback)
        opts = opts or {}
        local params = {
            name = opts.name,
            body = opts.body,
            code = opts.code,
            from = opts.from,
            kind = opts.kind,
            severity = opts.severity,
            to = opts.to,
        }
        return request("shoal/threads/open", params, decode, callback)
    end

    ---Post in a thread: text, and optionally the code, edits and files it
    ---points at, a surface for the other side to answer, or an answer to the
    ---other side's latest surface.
    ---@param thread shoal.ThreadSelector
    ---@param opts {text: string, answer?: shoal.Answer, attach?: shoal.NewFile[], code?: shoal.NewCodeRef[], edits?: shoal.EditSelector[], from?: shoal.SpaceSelector, offer?: shoal.Offer}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.post = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            text = opts.text,
            answer = opts.answer,
            attach = opts.attach,
            code = opts.code,
            edits = opts.edits,
            from = opts.from,
            offer = opts.offer,
        }
        return request("shoal/threads/post", params, decode, callback)
    end

    ---Resolve a thread the caller opened, or one it holds as a review finding.
    ---@param thread shoal.ThreadSelector
    ---@param opts {outcome: shoal.Outcome, from?: shoal.SpaceSelector, issue?: string, of?: shoal.ThreadSelector, reason?: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.resolve = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            outcome = opts.outcome,
            from = opts.from,
            issue = opts.issue,
            of = opts.of,
            reason = opts.reason,
        }
        return request("shoal/threads/resolve", params, decode, callback)
    end

    ---Wait until the other side posts after the post `after`, or the thread
    ---is resolved; the thread then.
    ---@param thread shoal.ThreadSelector
    ---@param opts {after: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.await_post = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            after = opts.after,
        }
        return request("shoal/threads/await_post", params, decode, callback)
    end

    ---Reopen a thread the caller resolved.
    ---@param thread shoal.ThreadSelector
    ---@param opts? {from?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.reopen = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            from = opts.from,
        }
        return request("shoal/threads/reopen", params, decode, callback)
    end

    ---Hand the caller's role in a thread, its opener's or holder's, to the
    ---space `to`, else to the caller's coordinator. The caller stays linked
    ---to the thread unless `unlink`.
    ---@param thread shoal.ThreadSelector
    ---@param opts? {from?: shoal.SpaceSelector, note?: string, to?: shoal.SpaceSelector, unlink?: boolean}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.forward = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            from = opts.from,
            note = opts.note,
            to = opts.to,
            unlink = opts.unlink,
        }
        return request("shoal/threads/forward", params, decode, callback)
    end

    ---Bring spaces into a thread as participants, space 0 for the user, who
    ---read it and hear its posts from then on.
    ---@param thread shoal.ThreadSelector
    ---@param opts {spaces: shoal.SpaceSelector[], from?: shoal.SpaceSelector, note?: string}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.invite = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            spaces = opts.spaces,
            from = opts.from,
            note = opts.note,
        }
        return request("shoal/threads/invite", params, decode, callback)
    end

    ---Link a thread to a space as related, so the space's agent hears its new
    ---posts: the space `space`, else the caller's own.
    ---@param thread shoal.ThreadSelector
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.link = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            space = opts.space,
        }
        return request("shoal/threads/link", params, decode, callback)
    end

    ---Unlink a thread that a space links as related: the space `space`, else
    ---the caller's own.
    ---@param thread shoal.ThreadSelector
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Thread?)
    ---@return shoal.Thread|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.unlink = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            space = opts.space,
        }
        return request("shoal/threads/unlink", params, decode, callback)
    end

    ---Make the edits of a space's agent from now on for a thread, or for none
    ---without `thread`: the space `space`, else the caller's own. The thread
    ---they are for then.
    ---@param opts? {space?: shoal.SpaceSelector, thread?: shoal.ThreadSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ThreadsSwitchResult?)
    ---@return shoal.ThreadsSwitchResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.switch = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
            thread = opts.thread,
        }
        return request("shoal/threads/switch", params, decode, callback)
    end

    ---The thread the edits of a space's agent are for, if any: the space
    ---`space`, else the caller's own.
    ---@param opts? {space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.ThreadsCurrentResult?)
    ---@return shoal.ThreadsCurrentResult|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.current = function(opts, callback)
        opts = opts or {}
        local params = {
            space = opts.space,
        }
        return request("shoal/threads/current", params, decode, callback)
    end

    ---Put edits into a thread, out of any other. A bare number names an edit
    ---of the space `space`, else of the caller's own.
    ---@param thread shoal.ThreadSelector
    ---@param opts {edits: shoal.EditSelector[], space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Edit2[]?)
    ---@return shoal.Edit2[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.add_edits = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            edits = opts.edits,
            space = opts.space,
        }
        return request("shoal/threads/add_edits", params, decode, callback)
    end

    ---Take edits out of a thread. A bare number names an edit of the space
    ---`space`, else of the caller's own.
    ---@param thread shoal.ThreadSelector
    ---@param opts {edits: shoal.EditSelector[], space?: shoal.SpaceSelector}
    ---@param callback? fun(err: shoal.Error?, result: shoal.Edit2[]?)
    ---@return shoal.Edit2[]|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.
    api.threads.remove_edits = function(thread, opts, callback)
        opts = opts or {}
        local params = {
            thread = thread,
            edits = opts.edits,
            space = opts.space,
        }
        return request("shoal/threads/remove_edits", params, decode, callback)
    end
    return api
end
