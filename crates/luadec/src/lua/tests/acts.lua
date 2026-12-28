function Goal.Activate(self, ai, goal)
    local v1 = {}
    local v2 = {}
    local v3 = {}
    Common_Clear_Param(v1, v2, v3)
    if ai:HasSpecialEffectId(TARGET_SELF, 16203) then
        v1[1] = 20
        v1[13] = 80
    end
    v1[1] = SetCoolTime(ai, goal, 3026, 15, v1[1], 1)
    ai:SetStringIndexedNumber("Run_Odds", 100)
    v2[13] = REGIST_FUNC(ai, goal, Test_Act13)
    Common_Battle_Activate(ai, goal, v1, v2, self, v3)
end

function Test_Act13(ai, goal, paramTbl)
    local v1 = 3026
    local v2 = {3027, 3028}
    if ai:GetNumber(5) == 1 then
        goal:AddSubGoal(GOAL_COMMON_ComboTunable_SuccessAngle180, 10, v1, TARGET_ENE_0, v2[1], 0)
    end
    goal:AddSubGoal(GOAL_COMMON_ComboFinal, 10, v2[2], TARGET_ENE_0)
    goal:AddSubGoal(GOAL_COMMON_Wait, 2, 3000, 0, 0, 0)
end
