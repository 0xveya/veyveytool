local baseDist1 = 3
local v2 = 5

setup(1)
setup(2)

function outer(ai, goal)
    local distance = ai:GetDist(TARGET_ENE_0)
    if distance < 1 then
        close(1)
        if distance < 0.5 then
            close(2)
        end
        close(3)
    end

    while far(v2) do
        close(4)
    end

    goal:AddSubGoal(GOAL_COMMON_ApproachTarget, 5, TARGET_ENE_0, baseDist1, TARGET_SELF, false, -1)
end
