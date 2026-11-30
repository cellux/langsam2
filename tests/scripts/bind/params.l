(let [f (fn [x y &opt (z (+ x y)) & rest] (list x y z rest))]
  (list (f 1 2) (f 1 2 3) (f 1 2 3 4 5)))
