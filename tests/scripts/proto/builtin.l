(defprotocol Describe
  (describe [x] "generic"))

(extend-type Vector
  Describe
  (describe [x] (str "vector of " (len x))))

(list (describe @[1 2 3]) (describe 5))
