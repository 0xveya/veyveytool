function Goal.Activate(self, ai, goal)
    local probabilities = {}
    local acts = {}
    local paramTbls = {}
    Common_Clear_Param(probabilities, acts, paramTbls)
    if ai:HasSpecialEffectId(TARGET_SELF, 16203) then
        probabilities[1] = 20
        probabilities[13] = 80
    end

    probabilities[1] = SetCoolTime(ai, goal, 3026, 15, probabilities[1], 1)
    ai:SetStringIndexedNumber("Run_Odds", 100)
    acts[13] = REGIST_FUNC(ai, goal, Test_Act13)
    Common_Battle_Activate(ai, goal, probabilities, acts, self, paramTbls)
end

function Test_Act13(ai, goal, paramTbl)
    local animation = 3026
    local v2 = {3027, 3028}
    if ai:GetNumber(5) == 1 then
        goal:AddSubGoal(GOAL_COMMON_ComboTunable_SuccessAngle180, 10, animation, TARGET_ENE_0, v2[1], 0)
    end

    goal:AddSubGoal(GOAL_COMMON_ComboFinal, 10, v2[2], TARGET_ENE_0)
    goal:AddSubGoal(GOAL_COMMON_Wait, 2, 3000, 0, 0, 0)
end
