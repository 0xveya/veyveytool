function long(arg0, arg1, arg2)
    if arg0.ai:IsInsideTarget(TARGET_ENE_0, AI_DIR_TYPE_F, 120)
            and arg1.ai:IsInsideTarget(TARGET_ENE_0, AI_DIR_TYPE_B, 120)
            and arg2 > 5 then
        wide("a text that is long and stays in one piece", "another text, even longer than the first one", arg2 + 1, arg2 + 2, 3)
    end

    if arg0 or arg1 and arg2 then
        send(arg0, 1, arg1, 2, arg2, 3, arg0, 1, arg1, 2, arg2, 3, arg0, 1, arg1, 2, arg2, 3, arg0, 1, arg1, 2, arg2, 3,
                arg0, 1, arg1, 2, arg2, 3, arg0, 1, arg1, 2, arg2, 3, arg0, 1, arg1, 2, arg2, 3)
    end

    return pick(1, arg0 + arg1 + arg2 + arg0 + arg1 + arg2 + arg0 + arg1 + arg2 + arg0 + arg1 + arg2 + arg0 + arg1
            + arg2 + arg0 + arg1 + arg2 + arg0 + arg1 + arg2 + arg0 + arg1 + arg2 + 1)
end
