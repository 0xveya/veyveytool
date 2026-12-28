function loops(arg0)
    if near(arg0) then
        close(1)
    else
        close(2)
    end

    while far(arg0) do
        if near(arg0) then
            close(3)
        end
    end

    if near(arg0) then
        while far(1) do
            close(4)
        end
    end

    while far(2) do
        close(5)
    end

    close(6)
end
